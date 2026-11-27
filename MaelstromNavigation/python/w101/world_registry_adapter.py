#!/usr/bin/env python
"""world_registry_adapter.py — convert saved W101 nav artifacts into registry world context.

Read-only from already-saved offline artifacts: zone map summaries, candidate bindings and
route plans. Every entry is `candidate` with source hashes and `runtimeEnabled: false` carried
through — a graph path is not clearance, reachability or permission to move.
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

from w101_zone_route import ALIASES  # noqa: E402

MAX_BYTES = 32 * 1024 * 1024


def _read(path: Path | None) -> tuple[dict | None, str | None]:
    if not path or not path.is_file() or path.stat().st_size > MAX_BYTES:
        return None, None
    raw = path.read_bytes()
    value = json.loads(raw.decode("utf-8"))
    if not isinstance(value, dict):
        raise ValueError("world artifact must be a JSON object")
    return value, hashlib.sha256(raw).hexdigest()


def _slug(zone: str) -> str:
    return zone.strip().lower().replace("/", ".").replace(" ", "-")[:120]


def entries(
    zone_map_path: Path | None = None,
    route_path: Path | None = None,
    binding_path: Path | None = None,
    build: str = "unknown-build",
) -> dict:
    zone_map, map_hash = _read(zone_map_path)
    route, route_hash = _read(route_path)
    binding, binding_hash = _read(binding_path)
    if zone_map is None and route is None:
        raise ValueError("supply a saved zone map or route artifact")
    out: dict = {}

    def add(key: str, value, source: str) -> None:
        out[key] = {
            "value": value,
            "qualification": "candidate",
            "source": source,
            "buildSha256": build,
        }

    evidence = {
        "zoneMapSha256": map_hash,
        "routeSha256": route_hash,
        "bindingSha256": binding_hash,
        "evidenceGrade": "candidate",
        "runtimeEnabled": bool(
            (zone_map or {}).get("runtimeEnabled", False)
            or (route or {}).get("runtimeEnabled", False)
        ),
    }
    add("world.evidence", evidence, "saved-nav-artifacts")

    zones: set[str] = set()
    if zone_map:
        section = zone_map.get("commonsPavilion")
        if isinstance(section, dict):
            for node in section.get("nodes", []):
                if isinstance(node, dict) and isinstance(node.get("zone"), str):
                    zones.add(node["zone"])
    if route:
        for zone in route.get("zoneSequence", []):
            if isinstance(zone, str):
                zones.add(zone)
    for zone in sorted(zones):
        add(
            "world.zone." + _slug(zone),
            {"zone": zone, "evidenceSha256": map_hash or route_hash},
            "saved-nav-artifacts",
        )

    for alias, zone in ALIASES.items():
        add(
            "world.alias." + _slug(alias),
            {"alias": alias, "zone": zone},
            "zone-route-aliases",
        )

    if (
        route
        and isinstance(route.get("destination"), str)
        and route["destination"].strip()
    ):
        add(
            "world.route." + _slug(route["destination"]),
            {
                "destination": route.get("destination"),
                "destinationZone": route.get("destinationZone"),
                "zoneSequence": route.get("zoneSequence", []),
                "legs": len(route.get("legs", [])),
                "runtimeEnabled": route.get("runtimeEnabled", False),
                "finalInteractionVerified": route.get(
                    "finalInteractionVerified", False
                ),
            },
            "saved-route-plan",
        )
        for leg in route.get("legs", []):
            if (
                not isinstance(leg, dict)
                or not isinstance(leg.get("fromZone"), str)
                or not isinstance(leg.get("toZone"), str)
            ):
                continue
            anchor = leg.get("anchor") if isinstance(leg.get("anchor"), dict) else None
            add(
                "world.connector."
                + _slug(leg["fromZone"])
                + "--"
                + _slug(leg["toZone"]),
                {
                    "fromZone": leg["fromZone"],
                    "toZone": leg["toZone"],
                    "approach": anchor.get("approach") if anchor else None,
                    "arrival": anchor.get("arrival") if anchor else None,
                    "evidenceSha256": (
                        anchor.get("evidenceSha256", []) if anchor else []
                    ),
                    "requiresLocalAtlas": True,
                },
                "saved-route-anchor",
            )
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--zone-map",
        type=Path,
        default=ROOT / ".local/introspection/master-zone-map-121.json",
    )
    ap.add_argument(
        "--route",
        type=Path,
        default=ROOT / ".local/introspection/commons-pavilion-route-122.json",
    )
    ap.add_argument("--binding", type=Path, default=None)
    ap.add_argument("--build", default="unknown-build")
    ap.add_argument(
        "--registry", type=Path, default=None, help="ingest into a backend registry"
    )
    args = ap.parse_args()
    try:
        result = entries(args.zone_map, args.route, args.binding, args.build)
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    report = {"entries": len(result), "keys": sorted(result)}
    if args.registry:
        from backend_adapter import apply
        from backend_registry import Registry

        registry = (
            Registry.load(args.registry)
            if args.registry.is_file()
            else Registry("w101")
        )
        events = apply(registry, ROOT, args.build, extra=result)
        registry.save(args.registry)
        report.update({"registry": str(args.registry), "events": len(events)})
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
