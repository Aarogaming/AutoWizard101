"""Offline tests for tools/check_ffi_abi.py."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from check_ffi_abi import check_ffi_parity, extract_cs_imports, extract_rust_exports


class CheckFfiAbiTests(unittest.TestCase):
    def test_repo_ffi_parity_is_clean(self) -> None:
        missing = check_ffi_parity()
        self.assertEqual(missing, [])

    def test_detects_missing_rust_export(self) -> None:
        cs = '[DllImport(DllName)]\nprivate static extern IntPtr maelstrom_missing_fn();'
        rs = 'pub unsafe extern "C" fn maelstrom_other_fn() {}'
        self.assertEqual(extract_cs_imports(cs), {"maelstrom_missing_fn"})
        self.assertEqual(extract_rust_exports(rs), {"maelstrom_other_fn"})
        self.assertEqual(check_ffi_parity(cs, rs), ["maelstrom_missing_fn"])


if __name__ == "__main__":
    unittest.main()
