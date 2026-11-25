#!/usr/bin/env python
"""catalog_parity_map.py — emits the native JobFactCatalog ↔ MCP tool/fact mapping.

Usage: python tools/catalog_parity_map.py > catalog-parity-map.json | (--print)
Rolling (CORE-CATALOG-PARITY-AUDIT-01_MAP follow-up).
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Maps an MCP-exposed name to the native JobFactCatalog IDs that should mirror it
# (ROLLING: replace with implemented mirrors + add new native IDs for anything MCP-only).
NATIVE_MIRRORS: dict[str, list[str]] = {
    "maelstrom_observe_connected_target": ["interactionPrompt", "dialogue", "menu", "nativeIdle"],
    "maelstrom_get_w101_facts": ["health", "health.max", "health.percent", "mana", "mana.max",
                                  "energy", "potions", "quest.objective", "quest.area", "quest.target"],
    "maelstrom_read_circuit_snapshot": [],  # TODO(Q1): add circuit-snapshot native IDs
}


def main() -> int:
    mcp_names = sorted({k for v in NATIVE_MIRRORS.values() for k in v})  # implemented pairs
    text = json.dumps({"version": 1, "note": "native<->mcp ID mapping (rolling)",
                       "native_mirrors": NATIVE_MIRRORS, "mapped_native_ids": sorted(set().union(*NATIVE_MIRRORS.values()) or [])},
                      indent=2, ensure_ascii=False) + "\n"
    if "--print" in sys.argv or "print" not in [a for a in sys.argv if a.startswith("-")]:
        print(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
