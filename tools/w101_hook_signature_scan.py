"""Offline, read-only check of the UI-tree worker's hook signatures against an installed client file.

The UI-tree worker (w101_ui_tree.py) refuses to write to the client unless, in the live process, (1) the
root-window pattern matches exactly once, (2) the bytes at the match equal the expected entry instruction and
(3) the scratch pattern matches exactly once without overlapping the entry. This module runs the same three
checks on the executable FILE's code sections, so a patched build can be pre-screened before any live run.

Limits, stated plainly:
  * It reads the file only. It opens no process, reads no memory and sends no input.
  * It checks the file image, not the loaded process image. For unpacked x64 code with RIP-relative addressing
    these normally agree, but agreement is assumed, not proven; a passing scan is a pre-screen, not qualification.
  * It does not check that the matched code still means the same thing (same field offsets, same semantics).
    A byte-identical signature in changed code is the residual risk this cannot rule out.
  * The scanned region differs from the live scan. The worker's pattern_scan walks every committed memory
    region of the loaded module (data pages included) and handles each region separately; this module joins
    the file's executable sections into one blob. So a match that exists only in a non-code section is not
    seen here, and a match spanning two sections could be reported here that no live scan would find.
  * Reason codes are finer than the worker's. The worker maps both "no match" and "several matches" (wizwalker
    raises PatternMultipleResults) to root-signature-unavailable / scratch-signature-unavailable; this module
    reports root-pattern-not-unique and scratch-pattern-not-unique separately. The pass/fail verdict agrees.
  * The constants are the r13-current profile only (entry bytes, 4100-byte scratch); the archived r15 layout
    (3900 bytes, different entry) is not scanned.
"""

from __future__ import annotations

import json
import re
import struct
import sys
from dataclasses import dataclass, asdict
from pathlib import Path

import w101_ui_tree as ui_tree

# wizwalker RootWindowHook.pattern, third_party/wizwalker/wizwalker-master/wizwalker/memory/hooks.py.
ROOT_PATTERN = rb".......\x48\x8B\x01.......\xFF\x50\x70\x84"
ENTRY_SIZE = 7
SCRATCH_SIZE = 4100  # profile_for() r13-current scratch size

_IMAGE_SCN_CNT_CODE = 0x20
_IMAGE_SCN_MEM_EXECUTE = 0x20000000


class PeError(ValueError):
    pass


@dataclass(frozen=True)
class SignatureScan:
    root_matches: int
    scratch_matches: int
    entry_bytes_match: bool | None
    regions_overlap: bool | None
    ok: bool
    reason: str


def code_sections(data: bytes) -> list[tuple[str, int, bytes]]:
    """(name, virtual_address, raw_bytes) for each executable code section of a PE file."""
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise PeError("not a PE file")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if pe + 24 > len(data) or data[pe : pe + 4] != b"PE\0\0":
        raise PeError("missing PE signature")
    sections, optional_size = struct.unpack_from("<2xH12xH2x", data, pe + 4)
    table = pe + 24 + optional_size
    found = []
    for index in range(sections):
        offset = table + index * 40
        if offset + 40 > len(data):
            raise PeError("truncated section table")
        name, _vsize, virtual_address, raw_size, raw_pointer = struct.unpack_from(
            "<8sIIII", data, offset
        )
        flags = struct.unpack_from("<I", data, offset + 36)[0]
        if not flags & (_IMAGE_SCN_CNT_CODE | _IMAGE_SCN_MEM_EXECUTE):
            continue
        if raw_pointer + raw_size > len(data):
            raise PeError("section extends past end of file")
        found.append(
            (
                name.rstrip(b"\0").decode("ascii", "replace"),
                virtual_address,
                data[raw_pointer : raw_pointer + raw_size],
            )
        )
    if not found:
        raise PeError("no executable section")
    return found


def scan_text(text: bytes) -> SignatureScan:
    """Apply the worker's three checks to one blob of code bytes."""
    root = [m.start() for m in re.finditer(ROOT_PATTERN, text, re.DOTALL)]
    scratch = [
        m.start() for m in re.finditer(ui_tree.CURRENT_SCRATCH_PATTERN, text, re.DOTALL)
    ]
    if len(root) != 1:
        return SignatureScan(
            len(root),
            len(scratch),
            None,
            None,
            False,
            "root-pattern-not-unique" if root else "root-signature-unavailable",
        )
    entry_ok = text[root[0] : root[0] + ENTRY_SIZE] == ui_tree.CURRENT_ROOT_ENTRY
    if not entry_ok:
        return SignatureScan(
            1, len(scratch), False, None, False, "root-instruction-changed"
        )
    if len(scratch) != 1:
        return SignatureScan(
            1,
            len(scratch),
            True,
            None,
            False,
            (
                "scratch-pattern-not-unique"
                if scratch
                else "scratch-signature-unavailable"
            ),
        )
    overlap = root[0] < scratch[0] + SCRATCH_SIZE and scratch[0] < root[0] + ENTRY_SIZE
    if overlap:
        return SignatureScan(1, 1, True, True, False, "hook-regions-overlap")
    return SignatureScan(1, 1, True, False, True, "signatures-match")


def scan_file(path: str | Path) -> SignatureScan:
    """Scan every executable section as one logical module, as the live scan covers the whole module."""
    data = Path(path).read_bytes()
    blob = b"".join(raw for _name, _va, raw in code_sections(data))
    return scan_text(blob)


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print("usage: w101_hook_signature_scan.py <WizardGraphicalClient.exe>")
        return 2
    result = scan_file(argv[1])
    print(json.dumps(asdict(result), sort_keys=True))
    return 0 if result.ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
