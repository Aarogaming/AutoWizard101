#!/usr/bin/env python
"""Verify every [DllImport(DllName)] in MaelstromRustBridge.cs has a matching export in crates/maelstrom-ffi/src/lib.rs."""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BRIDGE_PATH = ROOT / "ProjectMaelstrom" / "ProjectMaelstrom" / "Utilities" / "MaelstromRustBridge.cs"
FFI_PATH = ROOT / "crates" / "maelstrom-ffi" / "src" / "lib.rs"

_DLL_IMPORT_RE = re.compile(
    r'\[DllImport\([^)]*\)\]\s*(?:#[^\n]*\n\s*)*(?:private|internal|public)\s+static\s+extern\s+[\w<>\[\]\*\s]+?\s+([A-Za-z0-9_]+)\s*\(',
    re.MULTILINE,
)
_RUST_EXPORT_RE = re.compile(
    r'pub\s+(?:unsafe\s+)?extern\s+"C"\s+fn\s+([A-Za-z0-9_]+)\s*\('
)


def extract_cs_imports(cs_text: str) -> set[str]:
    return set(_DLL_IMPORT_RE.findall(cs_text))


def extract_rust_exports(rs_text: str) -> set[str]:
    return set(_RUST_EXPORT_RE.findall(rs_text))


def check_ffi_parity(
    cs_text: str | None = None, rs_text: str | None = None
) -> list[str]:
    cs = BRIDGE_PATH.read_text(encoding="utf-8") if cs_text is None else cs_text
    rs = FFI_PATH.read_text(encoding="utf-8") if rs_text is None else rs_text
    imports = extract_cs_imports(cs)
    exports = extract_rust_exports(rs)
    return sorted(imports - exports)


def main() -> int:
    missing = check_ffi_parity()
    if missing:
        print(
            "FFI ABI parity FAILED; missing Rust exports for DllImport(s): "
            + ", ".join(missing),
            file=sys.stderr,
        )
        return 1
    imports = extract_cs_imports(BRIDGE_PATH.read_text(encoding="utf-8"))
    print(f"FFI ABI parity OK: {len(imports)} C# DllImport(s) verified in maelstrom-ffi.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
