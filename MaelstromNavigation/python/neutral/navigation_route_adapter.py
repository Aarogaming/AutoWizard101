#!/usr/bin/env python
"""navigation_route_adapter.py — neutral navigation entries for the backend registry.

Converts saved nav summaries / zone-route plans into one qualified schema. A graph is a
candidate structural fact: it never proves clearance, reachability or permission to move.
No live client, hook, process read or input is used here.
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
import json

from backend_adapter import apply  # noqa: E402
from backend_registry import Registry  # noqa: E402

CONTRACT_VERSION = 1
MAX_INPUT_BYTES = 8 * 1024 * 1024


def _read(path: Path | None) -> dict | None:
    if not path or not path.is_file() or path.stat().st_size > MAX_INPUT_BYTES:
        return None
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return value if isinstance(value, dict) else None


def entries(
    summary_path: Path | None = None,
    route_path: Path | None = None,
    build: str = "unknown-build",
) -> dict:
    """Return {key: entry} in the neutral navigation contract; candidate qualification only."""
    out = {
        "navigation.route_contract": {
            "value": {
                "version": CONTRACT_VERSION,
                "fields": ["location", "destination", "route", "arrival"],
                "qualification": "candidate",
                "note": "graph path is not clearance, reachability or input permission",
            },
            "qualification": "documented",
            "source": "navigation-route-adapter",
            "buildSha256": build,
        }
    }
    summary = _read(summary_path)
    if summary:
        results = summary.get("results")
        if isinstance(results, list):
            names = []
            for result in results:
                if not isinstance(result, dict) or not isinstance(
                    result.get("archive"), str
                ):
                    continue
                key = "navigation.graph." + Path(result["archive"]).stem
                out[key] = {
                    "value": {
                        "archive": result["archive"],
                        "vertices": result.get("vertices"),
                        "edges": result.get("edges"),
                        "coordinateBounds": result.get("coordinateBounds"),
                        "exactPayloadConsumed": result.get("exactPayloadConsumed"),
                        "qualifiedWalkableGraph": result.get("qualifiedWalkableGraph"),
                    },
                    "qualification": "candidate",
                    "source": "w101_nav_graph offline summary",
                    "buildSha256": build,
                }
                names.append(result["archive"])
            out["navigation.graph_index"] = {
                "value": sorted(names),
                "qualification": "candidate",
                "source": "w101_nav_graph offline summary",
                "buildSha256": build,
            }
    route = _read(route_path)
    if route and "found" in route:
        out["navigation.route.planned"] = {
            "value": {
                "found": bool(route.get("found")),
                "reason": route.get("reason"),
                "legs": route.get("legs", []),
                "runtimeEnabled": bool(route.get("runtimeEnabled", False)),
                "entryConnector": route.get("entryConnector"),
            },
            "qualification": "candidate",
            "source": "w101_zone_route offline plan",
            "buildSha256": build,
        }
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--summary", type=Path, default=None, help="saved nav-structure-summary.json"
    )
    ap.add_argument(
        "--route", type=Path, default=None, help="saved w101_zone_route plan JSON"
    )
    ap.add_argument("--build", default="unknown-build")
    ap.add_argument("--registry", type=Path, required=True)
    args = ap.parse_args()
    registry = (
        Registry.load(args.registry) if args.registry.is_file() else Registry("w101")
    )
    extra = entries(args.summary, args.route, args.build)
    events = apply(registry, ROOT, args.build, extra=extra)
    registry.save(args.registry)
    print(
        json.dumps(
            {
                "version": registry.version,
                "entries": len(registry.entries),
                "events": [e["key"] for e in events],
            },
            indent=2,
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
