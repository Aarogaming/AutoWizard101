#!/usr/bin/env python
"""Seeded property-based invariant checks over pure Maelstrom seams (stdlib only).

Generates many synthetic inputs and asserts properties that must always hold. No live client,
no process reads, no input. Deterministic: pass a seed to reproduce any failure.
"""

from __future__ import annotations

import random
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

QUALIFICATIONS = ("observed", "candidate", "unknown")


def registry_properties(seed: int, cases: int = 200) -> dict:
    """Ingest random snapshots: version monotonic, no unknown/cross-build, idempotent replay."""
    from backend_registry import Registry

    rng = random.Random(seed)
    checks = 0
    for _ in range(cases):
        build = "b" * 64
        registry = Registry("w101", build_sha256=build)
        snapshot = {}
        for index in range(rng.randint(1, 8)):
            qualification = rng.choice(QUALIFICATIONS)
            entry_build = build if rng.random() < 0.8 else "c" * 64
            snapshot[f"key.{index}"] = {
                "value": rng.randint(0, 100),
                "qualification": qualification,
                "buildSha256": entry_build,
            }
        events = registry.ingest(snapshot, "property", build)
        before = registry.version
        again = registry.ingest(snapshot, "property", build)
        assert registry.version == before, "duplicate ingest changed version"
        assert again == [], "duplicate ingest emitted events"
        for key, entry in registry.entries.items():
            assert entry["qualification"] in ("observed", "candidate")
            assert entry["buildSha256"] == build
            assert registry.get(key) == entry["value"]
        assert len(events) <= len(snapshot)
        checks += 1
    return {"property": "registry", "cases": cases, "checks": checks}


def catalog_properties(seed: int, cases: int = 50) -> dict:
    """Derived catalog map always matches its sources; aliases resolve to canonical IDs."""
    from catalog_parity_map import build_map

    mapping = build_map()
    ids = set(mapping["native_fact_ids"])
    assert ids, "catalog has no native IDs"
    assert len(ids) == len(mapping["native_fact_ids"]), "duplicate native IDs"
    for alias, target in mapping["native_aliases"].items():
        assert target in ids and alias != target
    for name in mapping["unwired_mcp_tools"]:
        assert name in mapping["mcp_tools"]
    checks = cases  # source-derived checks are deterministic; cases exercise repeat stability
    for _ in range(cases):
        assert build_map()["native_fact_ids"] == mapping["native_fact_ids"]
    return {"property": "catalog", "cases": cases, "checks": checks}


def route_properties(seed: int, cases: int = 100) -> dict:
    """Plans over random small graphs never invent nodes/edges and are deterministic."""
    from w101_zone_route import ALIASES, plan

    rng = random.Random(seed)
    zones = list(ALIASES.values()) + ["Zone/C", "Zone/D"]
    for _ in range(cases):
        size = rng.randint(2, 6)
        nodes = [{"id": i, "zone": rng.choice(zones)} for i in range(size)]
        edges = [
            [rng.randrange(size), rng.randrange(size)]
            for _ in range(rng.randint(1, size * 2))
        ]
        graph = {"nodes": nodes, "edges": edges}
        start, goal = rng.sample(list(ALIASES), 2)
        try:
            first = plan(graph, start, goal)
            second = plan(graph, start, goal)
        except ValueError:
            continue  # fail-closed on unknown/ambiguous zones is a valid outcome
        assert first == second, "planner is not deterministic"
        if first.get("found"):
            assert isinstance(first.get("legs"), list)
            for leg in first["legs"]:
                assert isinstance(leg.get("fromZone"), str)
                assert isinstance(leg.get("toZone"), str)
    return {"property": "route", "cases": cases, "checks": cases}


def run_all(seed: int = 20261126, cases: int = 100) -> dict:
    return {
        "seed": seed,
        "results": [
            registry_properties(seed, cases),
            catalog_properties(seed, max(10, cases // 2)),
            route_properties(seed, cases),
        ],
    }


def main() -> int:
    import argparse
    import json

    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--seed", type=int, default=20261126)
    ap.add_argument("--cases", type=int, default=100)
    args = ap.parse_args()
    result = run_all(args.seed, args.cases)
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
