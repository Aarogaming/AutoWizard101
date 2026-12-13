#!/usr/bin/env python
"""backend_adapter.py — collect available backend context into qualified registry entries.

One adapter, many entry kinds (variables, counters, timers, profiles, environments).
Consumers read from the registry; after a patch only this adapter changes. No live reads,
no UI/capture: bounded local file reads + caller-supplied snapshots.
"""

from __future__ import annotations

import json
import re
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAX_REPORT_BYTES = 1_048_576
MAX_ENVIRONMENT_BYTES = 4 * 1024 * 1024


def collect_windows_report(path, build="unknown-build"):
    """Qualified window inventory from a saved `windows` command report (read-only)."""
    if (
        not path
        or not Path(path).is_file()
        or Path(path).stat().st_size > MAX_ENVIRONMENT_BYTES
    ):
        return {}
    try:
        report = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    windows = report.get("windows") if isinstance(report, dict) else None
    if not isinstance(windows, list):
        return {}
    summary = [
        {
            key: window.get(key)
            for key in ("processId", "processName", "title", "foreground")
        }
        for window in windows
        if isinstance(window, dict)
    ]
    out = {
        "session.windows": {
            "value": summary,
            "qualification": "candidate",
            "source": "saved-windows-report",
            "buildSha256": build,
        },
        "session.window_count": {
            "value": len(summary),
            "qualification": "candidate",
            "source": "saved-windows-report",
            "buildSha256": build,
        },
    }
    wizard = next(
        (
            window
            for window in windows
            if isinstance(window, dict)
            and window.get("processName") == "WizardGraphicalClient"
        ),
        None,
    )
    if wizard:
        out["session.wizard_window"] = {
            "value": {
                key: wizard.get(key)
                for key in ("handle", "processId", "startedUtcTicks")
            },
            "qualification": "candidate",
            "source": "saved-windows-report",
            "buildSha256": build,
        }
    return out


def collect_environment_snapshot(path, build="unknown-build"):
    """Qualified entries from tools/record_wizard101_environments.py's saved snapshot."""
    if not path:
        return {}
    snapshot_path = Path(path)
    if (
        not snapshot_path.is_file()
        or snapshot_path.stat().st_size > MAX_ENVIRONMENT_BYTES
    ):
        return {}
    try:
        report = json.loads(snapshot_path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    if not isinstance(report, dict):
        return {}
    out = {}
    environments = report.get("environments")
    if isinstance(environments, dict):
        out["environment.python_environments"] = _entry(
            {
                name: len(packages) if isinstance(packages, list) else 0
                for name, packages in environments.items()
            },
            "environment-snapshot",
            build,
        )
    sources = report.get("sources")
    if isinstance(sources, dict):
        out["environment.source_commits"] = _entry(
            {
                name: value.get("containing_repository_commit")
                for name, value in sources.items()
                if isinstance(value, dict)
            },
            "environment-snapshot",
            build,
        )
    tools = report.get("tools")
    if isinstance(tools, list):
        out["environment.tool_count"] = _entry(
            len(tools), "environment-snapshot", build
        )
    return out


def collect_reports(paths, build="unknown-build"):
    """Qualified entries from saved operation reports (wrapper JSON -> receipt artifacts)."""
    out = {}
    for raw_path in paths or []:
        wrapper_path = Path(raw_path)
        if not wrapper_path.is_file() or wrapper_path.stat().st_size > MAX_REPORT_BYTES:
            continue
        try:
            wrapper = json.loads(wrapper_path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        if not isinstance(wrapper, dict):
            continue
        attachment = wrapper.get("attachment")
        if isinstance(attachment, dict) and attachment.get("processId"):
            out["environment.client_pid"] = _entry(
                attachment["processId"], "operation-report", build
            )
            out["environment.client_start_ticks"] = _entry(
                attachment.get("startedUtcTicks"), "operation-report", build
            )
        receipt = wrapper.get("receipt")
        artifacts = receipt.get("artifacts") if isinstance(receipt, dict) else None
        for artifact in artifacts or []:
            report_path = Path(artifact)
            if (
                not report_path.is_file()
                or report_path.stat().st_size > MAX_REPORT_BYTES
            ):
                continue
            try:
                report = json.loads(report_path.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                continue
            if not isinstance(report, dict):
                continue
            for key in ("inputCount", "liveQualified", "cleanupConfirmed", "state"):
                if key in report:
                    snake = re.sub(r"(?<!^)(?=[A-Z])", "_", key).lower()
                    out["observation." + snake] = _entry(
                        report[key], "operation-report", build
                    )
            observation = report.get("observation")
            reading = None
            if isinstance(observation, dict):
                sample = observation.get("Sample")
                if isinstance(sample, dict):
                    reading = sample.get("Reading")
                if not isinstance(reading, dict):
                    reading = observation.get("Reading")
            if isinstance(reading, dict):
                target = reading.get("Target")
                if isinstance(target, dict) and isinstance(
                    target.get("ImageSha256"), str
                ):
                    out["environment.client_build"] = _entry(
                        target["ImageSha256"], "operation-report", build
                    )
    return out


def _entry(value, source, build, qualification="observed"):
    return {
        "value": value,
        "qualification": qualification,
        "source": source,
        "buildSha256": build,
        "observedUtcTicks": time.time_ns(),
    }


def collect(
    root=ROOT,
    build="unknown-build",
    extra=None,
    reports=None,
    environment_snapshot=None,
    windows_report=None,
):
    """Return a snapshot of every locally available backend context kind."""
    root = Path(root)
    out = {}
    out.update(collect_reports(reports, build))
    out.update(collect_environment_snapshot(environment_snapshot, build))
    out.update(collect_windows_report(windows_report, build))

    # environments — observed from the real local state
    out["environment.python"] = _entry(
        ".".join(map(str, sys.version_info[:3])), "python-runtime", build
    )
    out["environment.workspace"] = _entry(str(root), "local-filesystem", build)
    head = root / ".git" / "HEAD"
    if head.is_file() and head.stat().st_size < 4096:
        text = head.read_text(encoding="utf-8", errors="replace").strip()
        match = re.fullmatch(r"ref:\s+(refs/heads/.+)", text)
        out["environment.branch"] = _entry(
            match.group(1) if match else text[:120], "git-head", build
        )
        if match:
            ref = root / ".git" / match.group(1)
            if ref.is_file() and ref.stat().st_size < 4096:
                sha = ref.read_text(encoding="utf-8", errors="replace").strip()[:40]
                if re.fullmatch(r"[0-9a-f]{40}", sha):
                    out["environment.git_head"] = _entry(sha, "git-ref", build)
    calib = root / "games"
    if calib.is_dir():
        games = sorted(p.parent.name for p in calib.glob("*/calib.json"))
        out["environment.calib_games"] = _entry(games, "calibration-files", build)
    library = root / ".local" / "game-packs"
    if library.is_dir():
        versions = sum(1 for child in library.iterdir() if child.is_dir())
        out["environment.game_packs"] = _entry(versions, "game-pack-library", build)

    # caller-supplied kinds: variables / counters / timers / profiles
    for key, raw in (extra or {}).items():
        if not isinstance(key, str) or not key or len(key) > 120:
            continue
        value = raw.get("value") if isinstance(raw, dict) else raw
        qualification = (
            raw.get("qualification", "candidate")
            if isinstance(raw, dict)
            else "candidate"
        )
        source = (
            raw.get("source", "caller-snapshot")
            if isinstance(raw, dict)
            else "caller-snapshot"
        )
        build_value = raw.get("buildSha256", build) if isinstance(raw, dict) else build
        out[key] = _entry(value, source, build_value, qualification)
    return out


def apply(
    registry,
    root=ROOT,
    build="unknown-build",
    extra=None,
    reports=None,
    environment_snapshot=None,
    windows_report=None,
):
    """Collect + ingest; return the change events (the broadcast payload)."""
    return registry.ingest(
        collect(root, build, extra, reports, environment_snapshot, windows_report),
        "backend_adapter",
        build,
    )


def main() -> int:
    import argparse

    ap = argparse.ArgumentParser()
    ap.add_argument("--registry", required=True, type=Path)
    ap.add_argument("--root", type=Path, default=ROOT)
    ap.add_argument("--build", default="unknown-build")
    ap.add_argument(
        "--extra", type=Path, default=None, help="JSON snapshot of extra kinds"
    )
    ap.add_argument(
        "--reports",
        nargs="*",
        default=[],
        type=Path,
        help="saved operation report JSONs to ingest",
    )
    ap.add_argument(
        "--environment-snapshot",
        type=Path,
        default=None,
        help="environment-snapshot.json from record_wizard101_environments.py",
    )
    ap.add_argument(
        "--windows-report",
        type=Path,
        default=None,
        help="saved windows command report (candidate inventory)",
    )
    args = ap.parse_args()
    from backend_registry import Registry

    registry = (
        Registry.load(args.registry) if args.registry.is_file() else Registry("w101")
    )
    extra = json.loads(args.extra.read_text(encoding="utf-8")) if args.extra else None
    events = apply(
        registry,
        args.root,
        args.build,
        extra,
        args.reports,
        args.environment_snapshot,
        args.windows_report,
    )
    registry.save(args.registry)
    print(
        json.dumps(
            {
                "version": registry.version,
                "entries": len(registry.entries),
                "events": events,
            },
            indent=2,
            ensure_ascii=False,
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
