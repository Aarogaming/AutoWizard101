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


def _entry(value, source, build, qualification="observed"):
    return {
        "value": value,
        "qualification": qualification,
        "source": source,
        "buildSha256": build,
        "observedUtcTicks": time.time_ns(),
    }


def collect(root=ROOT, build="unknown-build", extra=None):
    """Return a snapshot of every locally available backend context kind."""
    root = Path(root)
    out = {}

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


def apply(registry, root=ROOT, build="unknown-build", extra=None):
    """Collect + ingest; return the change events (the broadcast payload)."""
    return registry.ingest(collect(root, build, extra), "backend_adapter", build)


def main() -> int:
    import argparse

    ap = argparse.ArgumentParser()
    ap.add_argument("--registry", required=True, type=Path)
    ap.add_argument("--root", type=Path, default=ROOT)
    ap.add_argument("--build", default="unknown-build")
    ap.add_argument(
        "--extra", type=Path, default=None, help="JSON snapshot of extra kinds"
    )
    args = ap.parse_args()
    from backend_registry import Registry

    registry = (
        Registry.load(args.registry) if args.registry.is_file() else Registry("w101")
    )
    extra = json.loads(args.extra.read_text(encoding="utf-8")) if args.extra else None
    events = apply(registry, args.root, args.build, extra)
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
