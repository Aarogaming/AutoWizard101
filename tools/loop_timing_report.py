"""Summarise per-frame loop latency from saved play reports (offline, read-only).

Live play loops write a "timing" block into their reports (LoopTiming in the native host): per stage
the sample count, median, 95th percentile and worst case in milliseconds. This finds those reports
under an operations folder and prints one row per run, newest first, so the next live rounds show
where time goes: frame age when read, decision time, input dispatch time, and capture-to-input.

Usage: python tools/loop_timing_report.py [operations-folder] [--limit N] [--json]
Default folder: %LOCALAPPDATA%/Maelstrom/operations
"""

import argparse
import json
import os
from pathlib import Path

REPORTS = ("skull-riders-play.json", "doodle-doug-play.json", "*-play.json")
STAGES = ("captureToReadMs", "decideMs", "dispatchMs", "captureToInputMs")


def find_reports(root):
    seen = set()
    for pattern in REPORTS:
        for path in root.glob(f"*/{pattern}"):
            if path not in seen:
                seen.add(path)
                yield path


def load(path):
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    timing = data.get("timing") if isinstance(data, dict) else None
    if not isinstance(timing, dict):
        return None
    return dict(
        run=path.parent.name,
        report=path.name,
        modified=path.stat().st_mtime,
        frames=timing.get("frames", 0),
        inputs=timing.get("inputs", 0),
        **{stage: timing.get(stage) for stage in STAGES},
    )


def cell(stats):
    if not isinstance(stats, dict):
        return "-"
    return f"{stats.get('P50')}/{stats.get('P95')}/{stats.get('Max')}"


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    default = Path(os.environ.get("LOCALAPPDATA", ".")) / "Maelstrom" / "operations"
    parser.add_argument("root", nargs="?", type=Path, default=default)
    parser.add_argument("--limit", type=int, default=20)
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    rows = [row for row in (load(p) for p in find_reports(args.root)) if row]
    rows.sort(key=lambda row: row["modified"], reverse=True)
    rows = rows[: args.limit]
    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print(
            "No play reports with timing yet (they appear after the next live rounds)."
        )
        return 0
    print("ms as median/p95/worst")
    print(
        f"{'report':<26} {'frames':>6} {'inputs':>6}  {'read':>14} {'decide':>12} {'dispatch':>14} {'capture->input':>16}"
    )
    for row in rows:
        print(
            f"{row['report']:<26} {row['frames']:>6} {row['inputs']:>6}  "
            f"{cell(row['captureToReadMs']):>14} {cell(row['decideMs']):>12} "
            f"{cell(row['dispatchMs']):>14} {cell(row['captureToInputMs']):>16}"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
