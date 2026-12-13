import hashlib
from pathlib import Path
import struct
import tempfile
import unittest
import zlib

from tools import w101_card_catalog as catalog


def text(value):
    value = value.encode("utf-8")
    return bytes([len(value) << 1]) + value


def template(type_id, fields, *, compressed=False):
    properties = b"".join(
        struct.pack("<II", (8 + len(value)) * 8, key) + value for key, value in fields
    )
    payload = struct.pack("<II", type_id, (4 + len(properties)) * 8) + properties
    if compressed:
        return (
            b"BINd\x0f\0\0\0\x01"
            + struct.pack("<I", len(payload))
            + zlib.compress(payload)
        )
    return b"BINd\x07\0\0\0" + payload


def effect_object(type_id, fields):
    properties = b"".join(
        struct.pack("<II", (8 + len(value)) * 8, key) + value for key, value in fields
    )
    return struct.pack("<II", type_id, 32 + len(properties) * 8) + properties


def effect_blob(objects):
    return bytes([len(objects) * 2]) + b"".join(objects)


class CardCatalogTests(unittest.TestCase):
    def test_named_localization_keys_preserve_namespace_spelling_and_suffix(self):
        tables = {
            "Spells": {"Fireblade": "Fireblade", "Some_Key": "Other"},
            "Spell": {"Fireblade": "Effect description"},
        }
        self.assertEqual("Fireblade", catalog.join_text("Spells_Fireblade", tables))
        self.assertEqual(
            "Effect description", catalog.join_text("Spell_Fireblade", tables)
        )
        self.assertEqual("Other", catalog.join_text("Spells_Some_Key", tables))
        self.assertIsNone(catalog.join_text("Spells_fireblade", tables))
        self.assertIsNone(catalog.join_text("Other_Fireblade", tables))

    def test_decodes_and_joins_exact_properties_including_tiered_and_snack(self):
        for snack, type_id, field, key, expected in (
            (False, 0x3C87D9BE, 0x665CD49C, "Spells_00000007", "Blade"),
            (True, 0x44A54A31, 0x8071C6F3, "PetSnacks_00000007", "Apple"),
        ):
            with self.subTest(snack=snack):
                fields = [
                    (field, text("Internal")),
                    (0xAABBCCDD, b"ignored"),
                    (0x91D8BC92, text(key)),
                ]
                candidate = catalog.decode_template(
                    template(type_id, fields, compressed=True), snack
                )
                tables = {
                    "Spells": {"00000007": "Blade"},
                    "PetSnacks": {"00000007": "Apple"},
                }
                self.assertEqual("Internal", candidate["internal_name"])
                self.assertEqual(
                    expected, catalog.join_text(candidate["display_name_key"], tables)
                )
                self.assertIsNone(catalog.join_text("00000007", tables))

    def test_decodes_numeric_accuracy_for_spells_only(self):
        accuracy_hash = next(iter(catalog.SPELL_NUMERIC))
        fields = [
            (0x665CD49C, text("Internal")),
            (accuracy_hash, struct.pack("<i", 70)),
        ]
        candidate = catalog.decode_template(
            template(0x6F1DC130, fields, compressed=True), False
        )
        self.assertEqual(70, candidate["accuracy"])

        # The same hash is not treated as numeric accuracy on a snack template.
        snack_fields = [
            (0x8071C6F3, text("Internal")),
            (accuracy_hash, struct.pack("<i", 70)),
        ]
        snack_candidate = catalog.decode_template(
            template(0x44A54A31, snack_fields, compressed=True), True
        )
        self.assertNotIn("accuracy", snack_candidate)

    def test_leaves_accuracy_unset_for_non_four_byte_values(self):
        accuracy_hash = next(iter(catalog.SPELL_NUMERIC))
        fields = [
            (0x665CD49C, text("Internal")),
            (accuracy_hash, b"\x01\x02\x03"),
        ]
        candidate = catalog.decode_template(
            template(0x6F1DC130, fields, compressed=True), False
        )
        self.assertNotIn("accuracy", candidate)

    def test_rejects_duplicate_numeric_accuracy_fields(self):
        accuracy_hash = next(iter(catalog.SPELL_NUMERIC))
        fields = [
            (0x665CD49C, text("Internal")),
            (accuracy_hash, struct.pack("<i", 70)),
            (accuracy_hash, struct.pack("<i", 80)),
        ]
        with self.assertRaisesRegex(ValueError, "duplicate"):
            catalog.decode_template(
                template(0x6F1DC130, fields, compressed=True), False
            )

    def test_decodes_a_multi_effect_list_and_ignores_unmapped_effect_fields(self):
        damage = effect_object(
            0x4908BC79,
            [
                (catalog.EFFECT_TYPE_HASH, text("kDamage")),
                (catalog.EFFECT_MAGNITUDE_HASH, struct.pack("<i", 80)),
                (catalog.EFFECT_TARGET_HASH, text("kEnemySingle")),
                (0xAABBCCDD, b"ignored"),
            ],
        )
        dot = effect_object(
            0x4908BC79,
            [
                (catalog.EFFECT_TYPE_HASH, text("kDamageOverTime")),
                (catalog.EFFECT_MAGNITUDE_HASH, struct.pack("<i", 495)),
                (catalog.EFFECT_TARGET_HASH, text("kEnemySingle")),
            ],
        )
        self.assertEqual(
            [
                {
                    "effect_type": "kDamage",
                    "magnitude": 80,
                    "target": "kEnemySingle",
                },
                {
                    "effect_type": "kDamageOverTime",
                    "magnitude": 495,
                    "target": "kEnemySingle",
                },
            ],
            catalog.decode_effects(effect_blob([damage, dot])),
        )

    def test_decode_effects_treats_an_empty_blob_as_no_effects(self):
        self.assertEqual([], catalog.decode_effects(b""))
        self.assertEqual([], catalog.decode_effects(b"\x00"))

    def test_decode_effects_rejects_truncated_blobs(self):
        valid = effect_blob(
            [
                effect_object(
                    0x4908BC79, [(catalog.EFFECT_MAGNITUDE_HASH, struct.pack("<i", 1))]
                )
            ]
        )
        with self.assertRaisesRegex(ValueError, "BINd effect"):
            catalog.decode_effects(valid[:-1])

    def test_decode_template_includes_effects_for_spells_not_snacks(self):
        effects_blob = effect_blob(
            [
                effect_object(
                    0x4908BC79,
                    [
                        (catalog.EFFECT_TYPE_HASH, text("kModifyOutgoingDamage")),
                        (catalog.EFFECT_MAGNITUDE_HASH, struct.pack("<i", 35)),
                        (catalog.EFFECT_TARGET_HASH, text("kFriendlySingle")),
                    ],
                )
            ]
        )
        spell_fields = [
            (0x665CD49C, text("Fireblade")),
            (catalog.EFFECT_LIST_HASH, effects_blob),
        ]
        candidate = catalog.decode_template(
            template(0x6F1DC130, spell_fields, compressed=True), False
        )
        self.assertEqual(
            [
                {
                    "effect_type": "kModifyOutgoingDamage",
                    "magnitude": 35,
                    "target": "kFriendlySingle",
                }
            ],
            candidate["effects"],
        )

        snack_fields = [
            (0x8071C6F3, text("Internal")),
            (catalog.EFFECT_LIST_HASH, effects_blob),
        ]
        snack_candidate = catalog.decode_template(
            template(0x44A54A31, snack_fields, compressed=True), True
        )
        self.assertNotIn("effects", snack_candidate)

    def test_rejects_duplicate_effect_list_fields(self):
        effects_blob = effect_blob([])
        fields = [
            (0x665CD49C, text("Internal")),
            (catalog.EFFECT_LIST_HASH, effects_blob),
            (catalog.EFFECT_LIST_HASH, effects_blob),
        ]
        with self.assertRaisesRegex(ValueError, "duplicate"):
            catalog.decode_template(
                template(0x6F1DC130, fields, compressed=True), False
            )

    def test_skips_bit_fields_with_alignment_padding(self):
        first = struct.pack("<II", 65, 0xAABBCCDD) + b"\x01"
        last = text("Spells_00000007")
        second = struct.pack("<II", 7 + (8 + len(last)) * 8, 0x91D8BC92) + last
        data = b"BINd\x07\0\0\0" + struct.pack(
            "<II", 0x6F1DC130, (4 + len(first + second)) * 8
        )
        self.assertEqual(
            "Spells_00000007",
            catalog.decode_template(data + first + second, False)["display_name_key"],
        )

    def test_rejects_truncation_and_duplicate_mapped_fields(self):
        valid = template(0x6F1DC130, [(0x91D8BC92, text("Spells_00000007"))])
        with self.assertRaisesRegex(ValueError, "object length"):
            catalog.decode_template(valid[:-1], False)
        value = text("Spells_00000007")
        duplicate = template(0x6F1DC130, [(0x91D8BC92, value), (0x91D8BC92, value)])
        with self.assertRaisesRegex(ValueError, "duplicate"):
            catalog.decode_template(duplicate, False)

    def test_build_preserves_distinct_variants_and_checks_the_journal_pin(self):
        payload = template(0x6F1DC130, [(0x91D8BC92, text("Spells_00000007"))])
        names = [b"Spells/Fire.xml\0", b"Spells/TreasureCards/Fire TC.xml\0"]
        header = b"KIWAD" + struct.pack("<II", 1, len(names))
        start = len(header) + sum(catalog.ENTRY.size + len(name) for name in names)
        records = b"".join(
            catalog.ENTRY.pack(
                start + i * len(payload), len(payload), 0xFFFFFFFF, 0, 0, len(name)
            )
            + name
            for i, name in enumerate(names)
        )
        localization = {
            "schemaVersion": 1,
            "locale": "en-US",
            "journalSha256": hashlib.sha256(header + records).hexdigest(),
            "tables": {
                "Spells": {
                    "sourceMember": "Locale/en-US/Spells.lang",
                    "sha256": "test",
                    "records": [{"key": "00000007", "text": "Fire"}],
                }
            },
        }
        with tempfile.TemporaryDirectory() as path:
            wad = Path(path) / "Root.wad"
            wad.write_bytes(header + records + payload * len(names))
            result = catalog.build(wad, localization)
            self.assertEqual(
                ["spell", "treasure"], [item["kind"] for item in result["records"]]
            )
            self.assertEqual(
                ["Fire", "Fire"], [item["display_name"] for item in result["records"]]
            )
            self.assertFalse(result["action_authority"])
            with self.assertRaisesRegex(ValueError, "journal differs"):
                catalog.build(wad, localization | {"journalSha256": "bad"})
