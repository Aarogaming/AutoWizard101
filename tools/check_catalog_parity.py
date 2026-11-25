#!/usr/bin/env python
"""check_catalog_parity.py — G12 parity mapping: native JobFactCatalog IDs vs MCP tools.

Offline read-only: parses tools/maelstrom_mcp_server.py (TOOL_CLASSES) and
ProjectMaelstrom/.../JobFactCatalog.cs (native fact IDs + producers). Prints a parity
register. Live run: `python tools/check_catalog_parity.py`.
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def native_ids() -> list[str]:
    src = (ROOT / "ProjectMaelstrom" / "ProjectMaelstrom" / "Utilities" / "JobFactCatalog.cs").read_text(encoding="utf-8")
    ids = re.findall(r'new JobFactDefinition\("([a-zA-Z0-9._-]+)"', src)
    return sorted(set(ids))


def mcp_catalog() -> list[tuple[str, str]]:
    sys.path.insert(0, str(ROOT / "tools"))
    from maelstrom_mcp_server import TOOL_CLASSES  # type: ignore
    return sorted(TOOL_CLASSES.items())


def main() -> int:
    native, mcp = set(native_ids()), {name for name, _ in mcp_catalog()}
    only_mcp, only_native = sorted(mcp - native), sorted(native - mcp)
    print(f"native_count={len(native)} mcp_count={len(mcp)}")
    print(f"MCP-only ({len(only_mcp)}): {only_mcp}")
    print(f"native-only ({len(only_native)}): {only_native}")
    print("names_identical_subset=" + str(sorted(mcp & native)))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
