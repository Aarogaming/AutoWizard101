"""Offline tests for the DRAFT combat layout for client 12fe6958. Synthetic memory only; no game or process access.

Runs the existing tools/tests/test_w101_combat_reader.py suite against the draft module (regression), then the
draft-specific tests below. The draft module lives next to this file and is never installed over tools/.
"""

import importlib.util
from pathlib import Path
import struct
import sys
import unittest

HERE = Path(__file__).resolve().parent
REPO = next(
    p
    for p in HERE.parents
    if (p / "tools" / "tests" / "test_w101_combat_reader.py").is_file()
)


def _load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


reader = _load("w101_combat_reader", HERE / "w101_combat_reader.py")
existing = _load(
    "existing_combat_reader_tests",
    REPO / "tools" / "tests" / "test_w101_combat_reader.py",
)
assert existing.reader is reader, "existing tests must exercise the draft module"

DEV = "deimos-development-df2283f"
DRAFT = "deimos-12fe6958-draft"
NEW_IMAGE = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960"
OLD_IMAGE = "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114"


class DraftLayoutTests(unittest.IsolatedAsyncioTestCase):
    async def test_old_layout_is_refused_on_the_new_build_before_any_read(self):
        memory = existing.Memory()
        binding, _ = memory.participant(DEV)
        with self.assertRaisesRegex(ValueError, "does not match the client build"):
            await reader.read_combat_fields(
                memory.read, [binding], layout_id=DEV, client_image=NEW_IMAGE
            )
        self.assertEqual([], memory.calls)

    async def test_draft_layout_is_refused_on_any_other_build(self):
        memory = existing.Memory()
        binding, _ = memory.participant(DRAFT)
        for image in (None, OLD_IMAGE, "0" * 64):
            with self.subTest(image=image):
                with self.assertRaises(ValueError):
                    await reader.read_combat_fields(
                        memory.read, [binding], layout_id=DRAFT, client_image=image
                    )
        self.assertEqual([], memory.calls)

    async def test_reviewed_build_keeps_its_layout(self):
        memory = existing.Memory()
        binding, _ = memory.participant(DEV)
        result = await reader.read_combat_fields(
            memory.read, [binding], layout_id=DEV, client_image=OLD_IMAGE
        )
        self.assertEqual(1, len(result["participants"]))

    async def test_draft_reads_the_moved_participant_pointer_and_never_the_old_one(
        self,
    ):
        memory = existing.Memory()
        binding, addresses = memory.participant(DRAFT)
        result = await reader.read_combat_fields(
            memory.read, [binding], layout_id=DRAFT, client_image=NEW_IMAGE
        )
        self.assertEqual([], result["rejected"])
        self.assertEqual(
            (200, 300),
            (
                result["participants"][0]["health"],
                result["participants"][0]["maxHealth"],
            ),
        )
        self.assertIn((binding.address + 0x768, 8), memory.calls)
        self.assertNotIn((binding.address + 0x760, 8), memory.calls)
        self.assertEqual("source-layout-only", result["qualification"])
        self.assertFalse(result["metadataQualified"])

    async def test_draft_reads_the_inferred_card_offsets_and_skips_checked(self):
        memory = existing.Memory()
        binding, _ = memory.card(DRAFT)
        result = await reader.read_combat_fields(
            memory.read, [binding], layout_id=DRAFT, client_image=NEW_IMAGE
        )
        self.assertEqual([], result["rejected"])
        self.assertEqual(1, len(result["cards"]))
        read_offsets = {
            address - binding.address
            for address, _ in memory.calls
            if 0 <= address - binding.address < 0x1000
        }
        self.assertIn(0x458, read_offsets)
        self.assertIn(0x4C0, read_offsets)
        self.assertNotIn(0x450, read_offsets)
        self.assertNotIn(0x4B8, read_offsets)
        self.assertNotIn(
            0x404, read_offsets
        )  # checked is unknown on this build and must not be read

    async def test_old_build_runtime_type_variants_are_not_carried_over(self):
        # ClientCombatParticipant was observed in a paired run on 818dbe66 only. On 12fe6958 it stays a type
        # mismatch (fail closed) until its own paired observation exists.
        memory = existing.Memory()
        binding, addresses = memory.participant(DRAFT)
        other = memory.typed("ClientCombatParticipant")
        vtable = struct.unpack("<Q", await memory.read(other, 8))[0]
        memory.pack(addresses["participant"], "<Q", vtable)
        result = await reader.read_combat_fields(
            memory.read, [binding], layout_id=DRAFT, client_image=NEW_IMAGE
        )
        self.assertEqual([], result["participants"])
        self.assertEqual("type-mismatch", result["rejected"][0]["reason"])

    def test_draft_layout_differs_from_the_reviewed_one_only_where_the_evidence_says(
        self,
    ):
        dev, draft = reader._LAYOUTS[DEV], reader._LAYOUTS[DRAFT]
        self.assertEqual(dev.participant_pointer + 8, draft.participant_pointer)
        self.assertEqual(dev.spell_pointer + 8, draft.spell_pointer)
        self.assertEqual(dev.grayed + 8, draft.grayed)
        self.assertIsNone(draft.checked)
        for field in ("spell_id", "treasure", "template_type", "health", "pip_pointer"):
            self.assertEqual(getattr(dev, field), getattr(draft, field), field)


def load_tests(loader, tests, pattern):
    suite = unittest.TestSuite()
    suite.addTests(loader.loadTestsFromModule(existing))
    suite.addTests(loader.loadTestsFromTestCase(DraftLayoutTests))
    return suite


if __name__ == "__main__":
    unittest.main()
