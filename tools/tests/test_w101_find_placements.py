from pathlib import Path
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from w101_find_placements import (
    MEMBER,
    NAME,
    OBJECT_TAG,
    POSITION,
    TEMPLATE,
    confirmed_text,
    neighborhood,
    placement_records,
    read_members,
)


def prop(key, payload):
    return struct.pack("<II", (8 + len(payload)) * 8, key) + payload


def record(name=b"Test object instance", template=3, position=(15, -20, 40)):
    fields = (
        prop(TEMPLATE, struct.pack("<Q", template))
        + prop(POSITION, struct.pack("<fff", *position))
        + prop(NAME, struct.pack("<H", len(name)) + name)
        + struct.pack("<II", 65, 0x1234)
        + b"\x01"
        + struct.pack("<II", 71, 0x2345)
    )
    return OBJECT_TAG + struct.pack("<I", 32 + len(fields) * 8) + fields


class FindPlacementsTests(unittest.TestCase):
    def test_requires_named_property_inside_placed_object(self):
        data = b"Test object instance" + record(name=b"Other instance") + record()
        hits = list(placement_records(data, "Test object instance", 3))
        self.assertEqual(len(hits), 1)
        self.assertEqual(hits[0][1], (15, -20, 40))

    def test_wrong_template_or_nonfinite_placement_rejected(self):
        with self.assertRaisesRegex(ValueError, "template ID"):
            list(placement_records(record(), "Test object instance", 4))
        with self.assertRaisesRegex(ValueError, "Invalid placement"):
            list(
                placement_records(
                    record(position=(float("inf"), 0, 0)), "Test object instance", 3
                )
            )

    def test_not_confused_by_raw_member_size_sentinel(self):
        name = b"gamedata.bin\0"
        offset = 13 + MEMBER.size + len(name)
        raw = b"KIWAD" + struct.pack("<II", 1, 1)
        raw += MEMBER.pack(offset, 3, 0xFFFFFFFF, 0, 0, len(name)) + name + b"abc"
        with tempfile.TemporaryDirectory() as temp:
            p = Path(temp) / "zone.wad"
            p.write_bytes(raw)
            self.assertEqual(
                read_members(p, {"gamedata.bin"}), {"gamedata.bin": b"abc"}
            )

    def test_zone_neighborhood_and_localization_evidence(self):
        nav = (
            struct.pack("<hhh", 2, 2, 0)
            + struct.pack("<fffh", 0, 0, 0, 0)
            + struct.pack("<fffh", 50, 0, 0, 1)
            + struct.pack("<Ihhhh", 2, 0, 1, 1, 0)
        )
        self.assertEqual(neighborhood(nav, (49, 0, 0)), (1, 1, [[0, 0, 50, 0]]))
        with self.assertRaisesRegex(ValueError, "no nearby"):
            neighborhood(nav, (900, 0, 0))
        raw = "1:Test\n00000000\n\nCollectible\n".encode("utf-16")
        self.assertEqual(
            confirmed_text(raw, "00000000", "Collectible")["text"], "Collectible"
        )
        with self.assertRaisesRegex(ValueError, "Missing or ambiguous"):
            confirmed_text(raw, "00000001", "Collectible")
