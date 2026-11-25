#!/usr/bin/env python
"""catalog_parity_map.py — G12: derived native JobFactCatalog <-> MCP mapping.

Read-only, derived from the actual sources (no hardcoded guesses):
- native fact IDs + aliases: ProjectMaelstrom/.../Utilities/JobFactCatalog.cs
- MCP tool register: tools/maelstrom_mcp_server.py (TOOL_CLASSES)
- fact surface: MCP maelstrom_get_w101_facts -> deck "facts" -> W101BackgroundFacts.Snapshot();
  W101FactsStore.Publish accepts only catalog IDs, so the MCP fact surface mirrors the whole
  native vocabulary (qualified Observed/Candidate/Unknown per fact).
- alias surface: MCP maelstrom_get_alias_register -> deck "snapshot" -> JobAliasRegister.Snapshot.
- unwired tools: detected from the MCP dispatcher (e.g. circuit scaffold returns an error).

Usage: python tools/catalog_parity_map.py [--print]
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CATALOG = (
    ROOT / "ProjectMaelstrom" / "ProjectMaelstrom" / "Utilities" / "JobFactCatalog.cs"
)
MCP_SERVER = ROOT / "tools" / "maelstrom_mcp_server.py"


def native_facts() -> list[dict]:
    """Parse the native catalog: id, producer availability, aliases (one definition per line)."""
    facts = []
    for line in CATALOG.read_text(encoding="utf-8").splitlines():
        match = re.search(r'new JobFactDefinition\("([a-zA-Z0-9._-]+)"', line)
        if not match:
            continue
        aliases = re.search(r"Aliases:\s*\[(.*?)\]", line)
        facts.append(
            {
                "id": match.group(1),
                "producer_available": ', "unavailable", false,' not in line,
                "aliases": (
                    re.findall(r'"([^"]+)"', aliases.group(1)) if aliases else []
                ),
            }
        )
    return facts


def mcp_tools() -> dict[str, str]:
    sys.path.insert(0, str(ROOT / "tools"))
    from maelstrom_mcp_server import TOOL_CLASSES  # type: ignore

    return dict(TOOL_CLASSES)


def unwired_tools() -> list[str]:
    """MCP tools whose dispatcher branch returns an unwired-scaffold error (no native handler)."""
    src = MCP_SERVER.read_text(encoding="utf-8")
    unwired = []
    for match in re.finditer(
        r'elif name in \{([^}]+)\}:\s*\n\s*return \{\s*\n\s*"ok": False,\s*\n\s*"error": "unwired_',
        src,
    ):
        unwired.extend(re.findall(r'"([^"]+)"', match.group(1)))
    return sorted(set(unwired))


def build_map() -> dict:
    facts = native_facts()
    ids = sorted(f["id"] for f in facts)
    aliases = {alias: f["id"] for f in facts for alias in f["aliases"]}
    tools = mcp_tools()
    unwired = unwired_tools()
    return {
        "version": 2,
        "note": "Derived native<->MCP parity map. Fact IDs are catalog-gated end to end "
        "(W101FactsStore.Publish); aliases resolve via JobFactCatalog.Find/JobAliasRegister.",
        "native_fact_ids": ids,
        "native_aliases": dict(sorted(aliases.items())),
        "native_unavailable_producers": sorted(
            f["id"] for f in facts if not f["producer_available"]
        ),
        "mcp_tools": dict(sorted(tools.items())),
        "fact_surfaces": {
            "maelstrom_get_w101_facts": {
                "deck_command": "facts",
                "native_source": "W101BackgroundFacts.Snapshot",
                "mirrors_native_ids": ids,
            },
            "maelstrom_get_alias_register": {
                "deck_command": "snapshot",
                "native_source": "JobAliasRegister.Snapshot",
                "alias_to_canonical": dict(sorted(aliases.items())),
            },
            "maelstrom_observe_connected_target": {
                "deck_command": "observe",
                "native_source": "JobDeckHost.Observe",
                "note": "Observation lifecycle; publishes into the same catalog-gated fact store.",
                "mirrors_native_ids": [],
            },
        },
        "unwired_mcp_tools": unwired,
        "mcp_tools_without_fact_surface": sorted(
            name
            for name in tools
            if name
            not in {
                "maelstrom_get_w101_facts",
                "maelstrom_get_alias_register",
                "maelstrom_observe_connected_target",
            }
            and name not in unwired
        ),
    }


def main() -> int:
    print(json.dumps(build_map(), indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
