#!/usr/bin/env python
"""backend_registry_watch.py — broadcast registry changes via the existing registry file.

No new server, socket or pipe: the registry is atomically replaced on ingest and carries a
`version` + `lastEvents`. Consumers (C#, Python, Rust) watch that file — the same file-
exchange pattern as the native `--deck-api` bridge. This is the notification transport;
the registry file remains the source of truth.
"""

from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from backend_registry import Registry  # noqa: E402


def changes(path, timeout=None, interval=0.25):
    """Yield one notice per registry version increase; first observation is the baseline."""
    path = Path(path)
    seen = None
    deadline = time.monotonic() + timeout if timeout is not None else None
    while deadline is None or time.monotonic() < deadline:
        if path.is_file():
            try:
                registry = Registry.load(path)
            except (OSError, ValueError):
                pass  # atomic replace in progress; retry next tick
            else:
                if seen is None:
                    seen = registry.version
                elif registry.version > seen:
                    seen = registry.version
                    yield {
                        "registry": str(path),
                        "version": registry.version,
                        "gameId": registry.game_id,
                        "buildSha256": registry.build_sha256,
                        "events": registry.last_events,
                    }
        time.sleep(interval)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--registry", required=True, type=Path)
    ap.add_argument(
        "--timeout",
        type=float,
        default=None,
        help="seconds to watch (default: until stopped)",
    )
    ap.add_argument("--interval", type=float, default=0.25)
    ap.add_argument(
        "--events-out", type=Path, default=None, help="append notices as JSONL"
    )
    args = ap.parse_args()
    for notice in changes(args.registry, args.timeout, args.interval):
        line = json.dumps(notice, ensure_ascii=False)
        print(line)
        if args.events_out:
            args.events_out.parent.mkdir(parents=True, exist_ok=True)
            with args.events_out.open("a", encoding="utf-8") as handle:
                handle.write(line + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
