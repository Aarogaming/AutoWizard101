#!/usr/bin/env python
"""hypothesis_ledger_cli.py — read-only status/query for the build-review ledger.

The ledger itself never promotes a build or authorises an investigation; this CLI only
reports state. `investigations` returns open items solely when the caller supplies an explicit
--permitted flag, mirroring Ledger.next_investigations.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from w101_hypothesis_ledger import load  # noqa: E402


def status(path: Path, build: str | None) -> dict:
    ledger = load(str(path))
    counts: dict[str, int] = {}
    for hypothesis in ledger.all():
        counts[hypothesis.status] = counts.get(hypothesis.status, 0) + 1
    blockers = ledger.promotion_blockers(build) if build else []
    return {
        "total": len(ledger),
        "statuses": counts,
        "build": build,
        "promotion_blockers": blockers,
        "promotion_ready": not blockers if build else None,
    }


def investigations(path: Path, build: str | None, permitted: bool) -> dict:
    ledger = load(str(path))
    items = ledger.next_investigations(permitted, build)
    return {
        "permitted": permitted,
        "count": len(items),
        "items": [
            {
                "id": item.id,
                "subject": item.subject,
                "kind": item.kind,
                "status": item.status,
            }
            for item in items
        ],
        "note": "read-only candidates; the caller owns the decision to investigate",
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    sub = ap.add_subparsers(dest="command", required=True)
    for name in ("status", "investigations"):
        parser = sub.add_parser(name)
        parser.add_argument("ledger", type=Path)
        parser.add_argument("--build", default=None)
        if name == "investigations":
            parser.add_argument(
                "--permitted",
                action="store_true",
                help="assert investigations are permitted for this call",
            )
    args = ap.parse_args()
    try:
        result = (
            status(args.ledger, args.build)
            if args.command == "status"
            else investigations(args.ledger, args.build, args.permitted)
        )
    except (OSError, ValueError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
