#!/usr/bin/env python
"""navigation_plan.py — phase 2 offline planner: destination name → candidate zone route.

Combines a saved zone graph with the existing `w101_zone_route.plan` and the backend registry's
destination/location entries. Never contacts a client, installs a hook, sends input or claims
physical clearance. Output is a candidate plan for local qualification.
"""

from __future__ import annotations
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
for _p in (
    ROOT / "tools",
    ROOT / "MaelstromNavigation" / "python" / "contracts",
    ROOT / "MaelstromNavigation" / "python" / "neutral",
    ROOT / "MaelstromNavigation" / "python" / "w101",
    ROOT / "MaelstromNavigation" / "python" / "research",
):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

import argparse
import hashlib
import json

from w101_zone_route import ALIASES, plan as zone_plan  # noqa: E402
from backend_context import context  # noqa: E402

MAX_GRAPH_BYTES = 32 * 1024 * 1024


def build_plan(
    graph_path: Path, start: str, destination: str, registry_path: Path | None = None
) -> dict:
    if not graph_path.is_file() or graph_path.stat().st_size > MAX_GRAPH_BYTES:
        raise ValueError("saved zone graph unavailable or over budget")
    raw = graph_path.read_bytes()
    graph = json.loads(raw.decode("utf-8"))
    if (
        not isinstance(graph, dict)
        or not isinstance(graph.get("nodes"), list)
        or not isinstance(graph.get("edges"), list)
    ):
        raise ValueError("unsupported zone graph")
    # Registry entries are context, not authority: a destination alias can only come from a
    # documented candidate/observed fact, and the caller still owns movement.
    if registry_path:
        start = (
            context(
                "navigation.location.zone",
                default=start,
                path=registry_path,
                require_observed=False,
            )
            or start
        )
        destination = (
            context(
                "navigation.destination.name",
                default=destination,
                path=registry_path,
                require_observed=False,
            )
            or destination
        )
    try:
        result = zone_plan(graph, start, destination)
    except (ValueError, KeyError) as error:
        result = {"found": False, "reason": str(error), "legs": []}
    return {
        "schemaVersion": 1,
        "kind": "navigation.planned-route",
        "qualification": "candidate",
        "evidenceGrade": graph.get("evidenceGrade", "unknown"),
        "graphSha256": hashlib.sha256(raw).hexdigest(),
        "runtimeEnabled": bool(graph.get("runtimeEnabled", False)),
        "start": start,
        "destination": destination,
        "found": bool(result.get("found")),
        "reason": result.get("reason"),
        "legs": result.get("legs", []),
        "aliases": sorted(ALIASES),
        "note": "zone-level candidate route from a saved graph; not clearance, reachability or input permission",
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--graph", type=Path, required=True)
    ap.add_argument("--start", default=None)
    ap.add_argument("--destination", default=None)
    ap.add_argument("--registry", type=Path, default=None)
    ap.add_argument("--output", type=Path, default=None)
    args = ap.parse_args()
    if not args.start or not args.destination:
        print(
            "ERROR: --start and --destination are required (or provide both via registry)",
            file=sys.stderr,
        )
        return 2
    try:
        result = build_plan(args.graph, args.start, args.destination, args.registry)
    except (OSError, ValueError, KeyError, json.JSONDecodeError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    text = json.dumps(result, indent=2, ensure_ascii=False) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(text, encoding="utf-8")
        print("plan written: " + str(args.output))
    else:
        print(text)
    return 0 if result["found"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
