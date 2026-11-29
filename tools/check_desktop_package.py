#!/usr/bin/env python
"""check_desktop_package.py — read-only audit of the portable build's explicit tool list.

Parses `scripts/build_desktop.ps1` without editing it, verifies every listed tool exists, and
reports which backend/diagnostics tools are absent from the package with a reason. The packaging
owner decides what to add; this tool never changes the build script or copies files.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIST_RE = re.compile(r"foreach\s*\(\s*\$name\s+in\s+@\(([^)]*)\)\s*\)")

# Tools required for the packaged offline authoring/check flow. Research-only tools are
# intentionally excluded and reported as such.
REQUIRED = {
    "check_catalog_parity.py": "catalog diff used by the parity gate",
    "catalog_parity_map.py": "native/MCP ID map used by the parity gate",
    "check_core_pack_contract_gates.py": "G2 acceptance gate runner",
    "pack_authoring_flow.py": "navigable authoring flow (G11)",
    "post_patch_gate.py": "one-command offline post-patch evidence",
    "check_project_board.py": "board validation",
}


def packaged_tools(script: Path) -> list[str]:
    text = script.read_text(encoding="utf-8")
    # The build script has several `$name` loops (ffmpeg, docs, tools). Only the loop
    # copying from `tools/$name` is the Python tool manifest.
    matches = [
        match
        for match in LIST_RE.finditer(text)
        if "tools/$name" in text[match.end() : match.end() + 200]
    ]
    if not matches:
        raise ValueError("explicit tools/$name copy list not found in build script")
    names = sorted(set(re.findall(r"'([^']+)'", matches[0].group(1))))
    if not any(name.endswith(".py") for name in names):
        raise ValueError("tool list contains no Python tools")
    return names


def check(script: Path) -> dict:
    tools = packaged_tools(script)
    missing_files = [name for name in tools if not (ROOT / "tools" / name).is_file()]
    absent = [
        {"tool": name, "reason": reason}
        for name, reason in sorted(REQUIRED.items())
        if name not in tools
    ]
    return {
        "schemaVersion": 1,
        "script": str(script),
        "packaged_tools": tools,
        "missing_files": missing_files,
        "absent_required": absent,
        "note": "read-only audit; packaging owner decides additions",
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--script", type=Path, default=ROOT / "scripts/build_desktop.ps1")
    args = ap.parse_args()
    try:
        result = check(args.script)
    except (OSError, ValueError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    # ASCII-safe output: the Windows console may be cp1252.
    print(json.dumps(result, indent=2, ensure_ascii=True))
    return 0 if (not result["missing_files"] and not result["absent_required"]) else 1


if __name__ == "__main__":
    raise SystemExit(main())
