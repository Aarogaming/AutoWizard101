"""Synthetic code bytes and synthetic PE files only; never reads the installed game."""

from pathlib import Path
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import w101_hook_signature_scan as scan
import w101_ui_tree as ui_tree

ENTRY = ui_tree.CURRENT_ROOT_ENTRY


def root_block(entry=ENTRY):
    return entry + b"\x48\x8b\x01" + b"\x00" * 7 + b"\xff\x50\x70\x84"


SCRATCH = (
    b"\x48\x89\x5c\x24\x00\x48\x89\x74\x24\x00\x48\x89\x7c\x24\x00"
    b"\x55\x41\x54\x41\x55\x41\x56\x41\x57"
    b"\x48\x8d\xac\x24\x00\x00\x00\x00\x48\x81\xec\x00\x00\x00\x00"
    b"\x48\x8b\x05\x00\x00\x00\x00\x48\x33\xc4\x48\x89\x85\x00\x00\x00\x00"
    b"\x4c\x8b\xf1" + b"\x00" * 7 + b"\x80" + b"\x00" * 6 + b"\x0f\x84\x00\x00\x00\x00"
)
PAD = b"\x90" * 6000


def pe_file(sections):
    """sections: list of (name, flags, raw_bytes)."""
    header = bytearray(0x40)
    header[:2] = b"MZ"
    struct.pack_into("<I", header, 0x3C, 0x40)
    coff = b"PE\0\0" + struct.pack("<HHIIIHH", 0x8664, len(sections), 0, 0, 0, 0, 0)
    table_size = 40 * len(sections)
    pointer = 0x40 + len(coff) + table_size
    table, body = b"", b""
    for name, flags, raw in sections:
        table += struct.pack(
            "<8sIIIIIIHHI",
            name.encode(),
            len(raw),
            0x1000,
            len(raw),
            pointer + len(body),
            0,
            0,
            0,
            0,
            flags,
        )
        body += raw
    return bytes(header) + coff + table + body


class ScanTextTests(unittest.TestCase):
    def test_unique_matching_signatures_pass(self):
        result = scan.scan_text(SCRATCH + PAD + root_block() + PAD)
        self.assertTrue(result.ok, result)
        self.assertEqual((result.root_matches, result.scratch_matches), (1, 1))
        self.assertEqual(result.reason, "signatures-match")

    def test_missing_root_pattern(self):
        result = scan.scan_text(SCRATCH + PAD)
        self.assertFalse(result.ok)
        self.assertEqual(result.reason, "root-signature-unavailable")

    def test_duplicate_root_pattern(self):
        result = scan.scan_text(SCRATCH + PAD + root_block() + PAD + root_block() + PAD)
        self.assertEqual(result.reason, "root-pattern-not-unique")
        self.assertEqual(result.root_matches, 2)

    def test_changed_entry_instruction_is_caught_even_though_the_pattern_still_matches(
        self,
    ):
        changed = bytes.fromhex("49 8b 8f d8 00 00 00")
        result = scan.scan_text(SCRATCH + PAD + root_block(changed) + PAD)
        self.assertFalse(result.ok)
        self.assertEqual(result.reason, "root-instruction-changed")
        self.assertIs(result.entry_bytes_match, False)

    def test_missing_scratch_pattern(self):
        result = scan.scan_text(PAD + root_block() + PAD)
        self.assertEqual(result.reason, "scratch-signature-unavailable")

    def test_duplicate_scratch_pattern(self):
        result = scan.scan_text(SCRATCH + PAD + SCRATCH + PAD + root_block() + PAD)
        self.assertEqual(result.reason, "scratch-pattern-not-unique")

    def test_overlapping_regions_are_rejected(self):
        result = scan.scan_text(SCRATCH + b"\x90" * 100 + root_block() + PAD)
        self.assertFalse(result.ok)
        self.assertEqual(result.reason, "hook-regions-overlap")

    def test_empty_input_is_not_a_pass(self):
        self.assertFalse(scan.scan_text(b"").ok)


class PeTests(unittest.TestCase):
    def test_only_executable_sections_are_returned(self):
        data = pe_file(
            [(".text", 0x60000020, b"CODE"), (".rdata", 0x40000040, b"DATA")]
        )
        sections = scan.code_sections(data)
        self.assertEqual([s[0] for s in sections], [".text"])
        self.assertEqual(sections[0][2], b"CODE")

    def test_not_a_pe_is_rejected(self):
        with self.assertRaises(scan.PeError):
            scan.code_sections(b"not a pe file" * 10)
        with self.assertRaises(scan.PeError):
            scan.code_sections(b"MZ" + b"\0" * 100)

    def test_no_executable_section_is_rejected(self):
        with self.assertRaises(scan.PeError):
            scan.code_sections(pe_file([(".rdata", 0x40000040, b"DATA")]))

    def test_section_past_end_of_file_is_rejected(self):
        data = pe_file([(".text", 0x60000020, b"CODE")])
        with self.assertRaises(scan.PeError):
            scan.code_sections(data[:-2])

    def test_scan_file_end_to_end(self):
        good = pe_file([(".text", 0x60000020, SCRATCH + PAD + root_block() + PAD)])
        bad = pe_file([(".text", 0x60000020, SCRATCH + PAD)])
        with tempfile.TemporaryDirectory() as tmp:
            good_path, bad_path = Path(tmp) / "good.exe", Path(tmp) / "bad.exe"
            good_path.write_bytes(good)
            bad_path.write_bytes(bad)
            self.assertTrue(scan.scan_file(good_path).ok)
            self.assertFalse(scan.scan_file(bad_path).ok)
            self.assertEqual(scan.main(["x", str(good_path)]), 0)
            self.assertEqual(scan.main(["x", str(bad_path)]), 1)
            self.assertEqual(scan.main(["x"]), 2)


class ParityTests(unittest.TestCase):
    def test_root_pattern_matches_the_upstream_source_when_present(self):
        upstream = (
            Path(__file__).resolve().parents[2]
            / "third_party/wizwalker/wizwalker-master/wizwalker/memory/hooks.py"
        )
        if not upstream.exists():
            self.skipTest("upstream wizwalker source not present")
        text = upstream.read_text(encoding="utf-8")
        marker = "class RootWindowHook(SimpleHook):\n    pattern = "
        start = text.index(marker) + len(marker)
        literal = text[start : text.index("\n", start)]
        self.assertEqual(
            eval(literal), scan.ROOT_PATTERN
        )  # noqa: S307 - literal from the repo's own vendored source

    def test_entry_size_matches_the_expected_entry(self):
        self.assertEqual(scan.ENTRY_SIZE, len(ui_tree.CURRENT_ROOT_ENTRY))


if __name__ == "__main__":
    unittest.main()
