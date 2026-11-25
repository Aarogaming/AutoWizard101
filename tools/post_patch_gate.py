#!/usr/bin/env python
"""post_patch_gate.py — one offline command composing the post-patch evidence chain.

Read-only: local files only. No live client contact, no hook install, no build-slot work,
no allowlist change. Optional inputs are reported as skipped, not failed.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

MAX_FILE_BYTES = 512 * 1024 * 1024


def check_image(exe: Path, expected: str | None) -> dict:
    if not exe.is_file() or exe.stat().st_size > MAX_FILE_BYTES:
        return {"status": "skip", "detail": "client executable unavailable"}
    digest = hashlib.sha256(exe.read_bytes()).hexdigest()
    return {
        "status": "ok" if not expected or digest == expected else "fail",
        "sha256": digest,
        "expected": expected,
    }


def check_pe(exe: Path) -> dict:
    if not exe.is_file():
        return {"status": "skip", "detail": "client executable unavailable"}
    from w101_hook_signature_scan import scan_file

    try:
        result = scan_file(exe)
    except Exception as error:
        return {"status": "fail", "detail": type(error).__name__ + ": " + str(error)}
    return {
        "status": "ok" if result.ok else "fail",
        "reason": result.reason,
        "root_matches": result.root_matches,
        "scratch_matches": result.scratch_matches,
    }


def check_rust_preflight(exe: Path, expected: str | None) -> dict:
    """Use an already-built runner binary; never trigger a build in this offline gate."""
    if not exe.is_file():
        return {"status": "skip", "detail": "client executable unavailable"}
    for name in ("maelstrom-runner.exe", "maelstrom-runner"):
        binary = ROOT / "target" / "debug" / name
        if binary.is_file():
            break
    else:
        return {
            "status": "skip",
            "detail": "no prebuilt runner; run --preflight in the coordinator slot",
        }
    command = [str(binary), "--preflight", str(exe)]
    if expected:
        command += ["--expect-hash", expected]
    try:
        result = subprocess.run(
            command, capture_output=True, text=True, timeout=30, cwd=ROOT, shell=False
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        return {"status": "fail", "detail": type(error).__name__}
    line = (
        result.stdout.strip().splitlines()[-1]
        if result.stdout.strip()
        else result.stderr.strip()
    )
    return {"status": "ok" if result.returncode == 0 else "fail", "detail": line[:400]}


def check_ledger(path: Path | None, build: str | None) -> dict:
    if not path or not path.is_file():
        return {"status": "skip", "detail": "no hypothesis ledger supplied"}
    from w101_hypothesis_ledger import load

    try:
        ledger = load(str(path))
    except Exception as error:
        return {"status": "fail", "detail": type(error).__name__ + ": " + str(error)}
    statuses: dict[str, int] = {}
    for hypothesis in ledger.all():
        statuses[hypothesis.status] = statuses.get(hypothesis.status, 0) + 1
    blockers = ledger.promotion_blockers(build) if build else []
    return {
        "status": "ok" if not blockers else "fail",
        "total": len(ledger),
        "statuses": statuses,
        "promotion_blockers": blockers[:20],
    }


def check_wizdiff(before: Path | None, after: Path | None) -> dict:
    if not before or not after:
        return {"status": "skip", "detail": "no patch XML pair supplied"}
    try:
        from wizdiff.dml_parser import parse_records_from_xml
        from wizard101_hub import compare_records

        def records(path):
            tables = parse_records_from_xml(Path(path).read_bytes())
            return [r for rows in tables.values() for r in rows if "SrcFileName" in r]

        result = compare_records(records(before), records(after), "SrcFileName")
    except Exception as error:
        return {"status": "fail", "detail": type(error).__name__ + ": " + str(error)}
    return {
        "status": "ok",
        "summary": (
            {
                key: len(value) if isinstance(value, (list, dict)) else value
                for key, value in result.items()
            }
            if isinstance(result, dict)
            else {"entries": len(result)}
        ),
    }


def check_update_hash(
    old: Path | None, new: Path | None, build: str, reviewed: str
) -> dict:
    if not old or not new:
        return {"status": "skip", "detail": "no decompile pair supplied"}
    from w101_update_hash_pipeline import build_update_hash_report

    try:
        report = build_update_hash_report(
            build,
            reviewed,
            old.read_text(encoding="utf-8"),
            new.read_text(encoding="utf-8"),
        )
    except Exception as error:
        return {"status": "fail", "detail": type(error).__name__ + ": " + str(error)}
    return {
        "status": "ok" if report.safe_to_review else "fail",
        "summary": report.summary,
        "recommendation": report.recommendation[:400],
    }


def check_smoke(tools: list[str]) -> dict:
    """Optional offline smoke per isolated reviewed-tool environment."""
    if not tools:
        return {"status": "skip", "detail": "no --smoke-tools selected"}
    results = {}
    for name in tools:
        python = ROOT / ".local" / "envs" / name / "Scripts" / "python.exe"
        if not python.is_file():
            results[name] = {
                "status": "skip",
                "detail": "isolated environment unavailable",
            }
            continue
        try:
            result = subprocess.run(
                [str(python), str(ROOT / "tools/smoke_wizard101_tool.py"), name],
                capture_output=True,
                text=True,
                timeout=90,
                cwd=ROOT,
                shell=False,
            )
        except (OSError, subprocess.TimeoutExpired) as error:
            results[name] = {"status": "fail", "detail": type(error).__name__}
            continue
        line = (
            result.stdout.strip().splitlines()[-1]
            if result.stdout.strip()
            else result.stderr.strip()
        )
        results[name] = {
            "status": "ok" if result.returncode == 0 else "fail",
            "detail": line[:300],
        }
    failed = [name for name, value in results.items() if value["status"] == "fail"]
    return {"status": "fail" if failed else "ok", "tools": results, "failed": failed}


def ingest_registry(
    registry_path: Path | None, environment_snapshot: Path | None, build: str
) -> dict:
    if not registry_path:
        return {"status": "skip", "detail": "no registry supplied"}
    from backend_adapter import apply
    from backend_registry import Registry
    from backend_context import context

    registry = (
        Registry.load(registry_path) if registry_path.is_file() else Registry("w101")
    )
    events = apply(registry, ROOT, build, environment_snapshot=environment_snapshot)
    registry.save(registry_path)
    return {
        "status": "ok",
        "version": registry.version,
        "entries": len(registry.entries),
        "events": len(events),
        "build_in_registry": context("environment.client_build", path=registry_path),
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--exe", type=Path, default=None, help="installed WizardGraphicalClient.exe"
    )
    ap.add_argument(
        "--build", default=None, help="expected SHA-256; defaults to measured hash"
    )
    ap.add_argument(
        "--reviewed",
        default="818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114",
    )
    ap.add_argument("--ledger", type=Path, default=None)
    ap.add_argument("--environment-snapshot", type=Path, default=None)
    ap.add_argument("--patch-before", type=Path, default=None)
    ap.add_argument("--patch-after", type=Path, default=None)
    ap.add_argument("--decompile-old", type=Path, default=None)
    ap.add_argument("--decompile-new", type=Path, default=None)
    ap.add_argument("--registry", type=Path, default=None)
    ap.add_argument(
        "--smoke-tools",
        nargs="*",
        default=[],
        help="optional offline smoke in isolated envs: companion dance deimos legacy moonlight",
    )
    ap.add_argument("--output", type=Path, default=None)
    args = ap.parse_args()

    build = args.build or (
        hashlib.sha256(args.exe.read_bytes()).hexdigest()
        if args.exe and args.exe.is_file()
        else "unknown-build"
    )
    exe = args.exe or Path(
        "C:/ProgramData/KingsIsle Entertainment/Wizard101/Bin/WizardGraphicalClient.exe"
    )
    checks = {
        "image_hash": check_image(exe, args.build),
        "pe_pre_screen": check_pe(exe),
        "rust_preflight": check_rust_preflight(exe, build),
        "hypothesis_ledger": check_ledger(args.ledger, build),
        "wizdiff": check_wizdiff(args.patch_before, args.patch_after),
        "update_hash": check_update_hash(
            args.decompile_old, args.decompile_new, build, args.reviewed
        ),
        "isolated_smoke": check_smoke(args.smoke_tools),
    }
    if not args.environment_snapshot:
        default = ROOT / ".local/artifacts/environment-snapshot.json"
        args.environment_snapshot = default if default.is_file() else None
    checks["registry_ingest"] = ingest_registry(
        args.registry, args.environment_snapshot, build
    )
    report = {
        "schemaVersion": 1,
        "mode": "offline_post_patch_gate",
        "build": build,
        "checks": checks,
        "ok": all(value["status"] != "fail" for value in checks.values()),
        "note": "Pre-screen and evidence only; never a promotion, live step or allowlist change.",
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(text, encoding="utf-8")
        print("report written: " + str(args.output))
    else:
        print(text)
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
