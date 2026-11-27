#!/usr/bin/env python
"""world_geocoder.py — resolve quest.area / destination text to a canonical W101 world zone.

Reads `world.zone.*` and `world.alias.*` from the backend registry; never invents a zone.
Ambiguous or unknown input stays unresolved with a reason — no guessed coordinates or routes.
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
import re

from backend_registry import Registry  # noqa: E402

MAX_TEXT = 200


def normalize(value: str) -> str:
    return " ".join(value.strip().casefold().split())


def zones_from_registry(registry: Registry) -> dict[str, str]:
    """Canonical zone set from world.zone.* entries (key suffix is a slug of the zone)."""
    result: dict[str, str] = {}
    for key, entry in registry.entries.items():
        if not key.startswith("world.zone."):
            continue
        value = entry["value"]
        zone = value.get("zone") if isinstance(value, dict) else None
        if isinstance(zone, str) and zone.strip():
            result[normalize(zone)] = zone
    return result


def aliases_from_registry(registry: Registry) -> dict[str, str]:
    result: dict[str, str] = {}
    for key, entry in registry.entries.items():
        if not key.startswith("world.alias."):
            continue
        value = entry["value"]
        if not isinstance(value, dict):
            continue
        alias, zone = value.get("alias"), value.get("zone")
        if (
            isinstance(alias, str)
            and isinstance(zone, str)
            and alias.strip()
            and zone.strip()
        ):
            result[normalize(alias)] = zone
    return result


def resolve(text: str, registry: Registry) -> dict:
    if not isinstance(text, str) or not text.strip() or len(text) > MAX_TEXT:
        raise ValueError("destination text must be 1-200 characters")
    value = normalize(text)
    zones = zones_from_registry(registry)
    aliases = aliases_from_registry(registry)
    if not zones:
        return {
            "input": text,
            "resolved": False,
            "reason": "no-world-zones-in-registry",
        }

    if value in zones:
        return {
            "input": text,
            "zone": zones[value],
            "confidence": 1.0,
            "method": "canonical-zone",
            "resolved": True,
            "qualification": "candidate",
        }
    if value in aliases:
        target = aliases[value]
        if target in zones.values():
            return {
                "input": text,
                "zone": target,
                "confidence": 1.0,
                "method": "registry-alias",
                "resolved": True,
                "qualification": "candidate",
            }
        return {
            "input": text,
            "resolved": False,
            "reason": "alias-zone-not-in-world-registry",
        }
    leaves = {zone.rsplit("/", 1)[-1].casefold(): zone for zone in zones.values()}
    if value in leaves:
        return {
            "input": text,
            "zone": leaves[value],
            "confidence": 0.9,
            "method": "zone-leaf",
            "resolved": True,
            "qualification": "candidate",
        }
    partial = sorted({zone for zone in zones.values() if value in zone.casefold()})
    if len(partial) == 1:
        return {
            "input": text,
            "zone": partial[0],
            "confidence": 0.6,
            "method": "zone-substring",
            "resolved": True,
            "qualification": "candidate",
        }
    if len(partial) > 1:
        return {
            "input": text,
            "resolved": False,
            "reason": "ambiguous-zone-match",
            "candidates": partial,
        }
    return {"input": text, "resolved": False, "reason": "no-zone-match"}


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--registry", type=Path, required=True)
    ap.add_argument(
        "--text", action="append", default=[], help="destination text; repeatable"
    )
    args = ap.parse_args()
    try:
        registry = Registry.load(args.registry)
        results = [resolve(text, registry) for text in args.text]
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    print(
        json.dumps(
            {"schemaVersion": 1, "results": results}, indent=2, ensure_ascii=False
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
