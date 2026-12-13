"""Synthetic local map/duel fixtures, never current-client qualification."""

import asyncio
import json
import struct
import unittest
from unittest.mock import patch

from test_w101_combat_reader import Memory
import w101_duel_reader as reader


class DuelMemory(Memory):
    def duel(self, duel_id, owners, *, phase=2, round_number=3):
        address = self.typed("Duel")
        vector = self.alloc()
        participants = []
        for i, owner in enumerate(owners):
            participant = self.typed("CombatParticipant")
            self.pack(participant + 112, "<Q", owner)
            self.pack(vector + i * 16, "<QQ", participant, 0)
            participants.append(participant)
        self.pack(address + 72, "<QQQ", duel_id, vector, vector + len(owners) * 16)
        self.pack(address + 192, "<ii", round_number, phase)
        return address, participants

    def manager(self, duels):
        manager = self.typed("ClientDuelManager")
        root = self.alloc()
        nodes = [self.alloc() for _ in duels]
        self.pack(manager + 8, "<Q", root)
        self.pack(root + 8, "<Q", nodes[0] if nodes else root)
        self.put(root + 25, b"\x01")
        for i, ((key, duel), node) in enumerate(zip(duels, nodes)):
            self.pack(
                node, "<QQQ", root, root, nodes[i + 1] if i + 1 < len(nodes) else root
            )
            self.pack(node + 32, "<QQ", key, duel)
        return manager, root, nodes


class DuelReaderTests(unittest.IsolatedAsyncioTestCase):
    async def observe(self, memory, manager, owners=("10", "20")):
        return await reader.read_duel_context(
            memory.read, manager, list(owners), layout_id=reader.LAYOUT_ID
        )

    async def test_reviewed_client_types_use_unchanged_owner_and_round_checks(self):
        memory = DuelMemory()
        duel, participants = memory.duel(200, [10, 20])
        manager, _, _ = memory.manager([(200, duel)])
        for address, name in (
            (duel, "ClientDuel"),
            (participants[0], "ClientCombatParticipant"),
        ):
            substitute = memory.typed(name)
            memory.put(address, await memory.read(substitute, 8))
        legacy = await self.observe(memory, manager)
        self.assertEqual("type-mismatch", legacy["reason"])
        current = await reader.read_duel_context(
            memory.read,
            manager,
            ["10", "20"],
            layout_id=reader.LAYOUT_ID,
            client_image=reader._TYPED_VARIANT_IMAGE,
        )
        self.assertEqual(
            ("matched", "200", 3),
            (current["status"], current["duelId"], current["round"]),
        )

    async def test_patched_manager_reads_advancing_round_in_same_owned_duel(self):
        memory = DuelMemory()
        duel, _ = memory.duel(200, [10, 20])
        manager, _, _ = memory.manager([(200, duel)])
        base = 0x10000000
        memory.put(
            base + 0x21388ED,
            bytes.fromhex("48 89 35 9c d0 28 01 48 8d 05 dd d0 cf 00 48 89 06"),
        )
        memory.pack(manager, "<Q", base + 0x2E359D8)
        kwargs = dict(
            layout_id=reader.LAYOUT_ID,
            client_image="12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960",
            image_base=base,
        )
        for number in (3, 4):
            memory.pack(duel + 192, "<ii", number, 2)
            result = await reader.read_duel_context(
                memory.read, manager, ["10"], **kwargs
            )
            self.assertEqual(
                ("200", number, "planning"),
                (result["duelId"], result["round"], result["phase"]),
            )
        memory.pack(manager, "<Q", base + 0x2E2F350)
        result = await reader.read_duel_context(memory.read, manager, ["10"], **kwargs)
        self.assertEqual("duel-manager-vtable-mismatch", result["reason"])

    async def test_unique_duel_matches_all_rooted_owners_not_first_duel(self):
        memory = DuelMemory()
        other, _ = memory.duel(100, [30, 40])
        selected, participants = memory.duel(200, [10, 20, 25])
        manager, root, nodes = memory.manager([(100, other), (200, selected)])
        result = await self.observe(memory, manager)
        self.assertEqual("matched", result["status"])
        self.assertEqual(
            ("200", "planning", 3), (result["duelId"], result["phase"], result["round"])
        )
        self.assertEqual(["10", "20", "25"], result["participantOwnerIds"])
        self.assertFalse(result["metadataQualified"])
        self.assertEqual("source-layout-only", result["qualification"])
        self.assertIsNone(result["outcome"])
        self.assertIsNone(result["winnerTeamId"])
        data = json.dumps(result)
        for address in [manager, root, selected] + nodes + participants:
            self.assertNotIn(str(address), data)
        self.assertLess(result["bytesRead"], 4096)
        self.assertLess(result["readCalls"], 100)

    async def test_current_duel_type_error_identifies_the_failed_object(self):
        memory = DuelMemory()
        duel, _ = memory.duel(200, [10, 20])
        manager, _, _ = memory.manager([(200, duel)])
        not_a_duel = memory.typed("Other")
        memory.put(duel, await memory.read(not_a_duel, 8))
        result = await reader.read_duel_context(
            memory.read,
            manager,
            ["10", "20"],
            layout_id=reader.LAYOUT_ID,
            client_image=reader._TYPED_VARIANT_IMAGE,
        )
        self.assertEqual("Duel:type-mismatch", result["reason"])
        self.assertIsNone(result["round"])

    async def test_exact_current_manager_constructor_and_vtable_replace_the_generic_stub(
        self,
    ):
        memory = DuelMemory()
        duel, _ = memory.duel(200, [10, 20])
        manager, _, _ = memory.manager([(200, duel)])
        image_base = 0x10000000
        memory.put(
            image_base + 0x213269D,
            bytes.fromhex("48 89 35 5c c2 28 01 48 8d 05 a5 cc cf 00 48 89 06"),
        )
        kwargs = dict(
            layout_id=reader.LAYOUT_ID,
            client_image=reader._TYPED_VARIANT_IMAGE,
            image_base=image_base,
        )
        memory.pack(manager, "<Q", image_base + 0x2E2F350)
        match = await reader.read_duel_context(
            memory.read, manager, ["10", "20"], **kwargs
        )
        self.assertEqual(("matched", 3), (match["status"], match["round"]))
        memory.pack(manager, "<Q", image_base + 0x2E2F358)
        mismatch = await reader.read_duel_context(
            memory.read, manager, ["10", "20"], **kwargs
        )
        self.assertEqual("duel-manager-vtable-mismatch", mismatch["reason"])
        self.assertIsNone(mismatch["round"])

    async def test_single_shared_owner_does_not_match_when_other_owner_missing(self):
        memory = DuelMemory()
        duel, _ = memory.duel(100, [10, 30])
        manager, _, _ = memory.manager([(100, duel)])
        result = await self.observe(memory, manager)
        self.assertEqual("no-matching-duel", result["reason"])
        self.assertIsNone(result["phase"])

    async def test_ambiguous_owner_match_remains_unknown(self):
        memory = DuelMemory()
        first, _ = memory.duel(100, [10, 20])
        second, _ = memory.duel(200, [10, 20])
        manager, _, _ = memory.manager([(100, first), (200, second)])
        result = await self.observe(memory, manager)
        self.assertEqual("ambiguous-duel", result["reason"])
        self.assertIsNone(result["duelId"])

    async def test_empty_map_is_unknown_never_victory(self):
        memory = DuelMemory()
        manager, _, _ = memory.manager([])
        result = await self.observe(memory, manager)
        self.assertEqual("unknown", result["status"])
        self.assertEqual("no-matching-duel", result["reason"])
        self.assertIsNone(result["outcome"])
        self.assertIsNone(result["phase"])

    async def test_phase_victory_or_ended_does_not_identify_player_win(self):
        for phase in (6, 7):
            with self.subTest(phase=phase):
                memory = DuelMemory()
                duel, _ = memory.duel(100, [10, 20], phase=phase)
                manager, _, _ = memory.manager([(100, duel)])
                result = await self.observe(memory, manager)
                self.assertEqual(reader.PHASES[phase], result["phase"])
                self.assertIsNone(result["outcome"])
                self.assertIsNone(result["winnerTeamId"])

    async def test_unknown_enum_or_negative_round_rejected(self):
        for phase, round_number in ((8, 1), (10, 1), (2, -1), (2, 10001)):
            with self.subTest(phase=phase, round_number=round_number):
                memory = DuelMemory()
                duel, _ = memory.duel(
                    100, [10, 20], phase=phase, round_number=round_number
                )
                manager, _, _ = memory.manager([(100, duel)])
                result = await self.observe(memory, manager)
                self.assertEqual("duel-phase-or-round", result["reason"])
                self.assertIsNone(result["phase"])

    async def test_duplicate_or_inconsistent_map_values_fail(self):
        for case in ("cycle", "key", "duel", "mismatch", "leaf"):
            with self.subTest(case=case):
                memory = DuelMemory()
                duel, _ = memory.duel(100, [10, 20])
                second, _ = memory.duel(200, [30, 40])
                manager, root, nodes = memory.manager([(100, duel), (200, second)])
                if case == "cycle":
                    memory.pack(nodes[0], "<Q", nodes[0])
                elif case == "key":
                    memory.pack(nodes[1] + 32, "<Q", 100)
                elif case == "duel":
                    memory.pack(nodes[1] + 40, "<Q", duel)
                elif case == "mismatch":
                    memory.pack(nodes[0] + 32, "<Q", 101)
                else:
                    memory.put(root + 25, b"\x00")
                result = await self.observe(memory, manager)
                self.assertEqual("unknown", result["status"])
                self.assertIn(
                    result["reason"],
                    (
                        "map-cycle-or-budget",
                        "duplicate-duel",
                        "duel-id-mismatch",
                        "map-sentinel",
                    ),
                )

    async def test_changed_phase_discards_match(self):
        memory = DuelMemory()
        duel, _ = memory.duel(100, [10, 20])
        manager, _, _ = memory.manager([(100, duel)])

        def mutate(address, count, reads):
            if address == duel + 192 and reads == 2:
                memory.pack(address + 4, "<i", 4)

        memory.on_read = mutate
        result = await self.observe(memory, manager)
        self.assertEqual("changed-duel-context", result["reason"])
        self.assertIsNone(result["phase"])

    async def test_changed_manager_discards_match(self):
        memory = DuelMemory()
        duel, _ = memory.duel(100, [10, 20])
        manager, _, _ = memory.manager([(100, duel)])

        def mutate(address, count, reads):
            if address == manager + 8 and reads == 2:
                memory.pack(address, "<Q", 0)

        memory.on_read = mutate
        result = await self.observe(memory, manager)
        self.assertEqual("changed-duel-context", result["reason"])

    async def test_participant_vector_and_duplicate_owners_rejected(self):
        for owners in ([10] * 2, list(range(1, 10))):
            memory = DuelMemory()
            duel, _ = memory.duel(100, owners)
            manager, _, _ = memory.manager([(100, duel)])
            result = await self.observe(memory, manager)
            self.assertIn(result["reason"], ("duplicate-owner", "participant-vector"))

    async def test_wrong_manager_type_does_not_read_map(self):
        memory = DuelMemory()
        manager = memory.typed("Duel")
        result = await self.observe(memory, manager)
        self.assertEqual("type-mismatch", result["reason"])
        self.assertNotIn((manager + 8, 8), memory.calls)

    async def test_budgets_bound_map_and_read_work(self):
        memory = DuelMemory()
        first, _ = memory.duel(100, [10, 20])
        second, _ = memory.duel(200, [30, 40])
        manager, _, _ = memory.manager([(100, first), (200, second)])
        for constant, budget, reason in (
            ("MAX_DUELS", 1, "map-cycle-or-budget"),
            ("MAX_BYTES", 80, "read-budget"),
            ("MAX_READS", 4, "read-budget"),
        ):
            with self.subTest(constant=constant):
                with patch.object(reader, constant, budget):
                    result = await self.observe(memory, manager)
                self.assertEqual(reason, result["reason"])
                self.assertIsNone(result["phase"])

    async def test_failures_are_unknown_and_exception_text_is_redacted(self):
        async def fail(address, count):
            raise RuntimeError("0xDEADBEEF private value")

        result = await reader.read_duel_context(
            fail, 0x100000, ["10"], layout_id=reader.LAYOUT_ID
        )
        self.assertEqual("read-failed", result["reason"])
        self.assertEqual("unknown", result["status"])
        self.assertNotIn("DEADBEEF", json.dumps(result))
        self.assertIsNone(result["phase"])

        async def cancel(address, count):
            raise asyncio.CancelledError()

        with self.assertRaises(asyncio.CancelledError):
            await reader.read_duel_context(
                cancel, 0x100000, ["10"], layout_id=reader.LAYOUT_ID
            )

    async def test_invalid_owner_bindings_are_rejected_without_reads(self):
        memory = DuelMemory()
        for owners in (
            [],
            ["0"],
            ["01"],
            ["1", "1"],
            [1],
            ["-1"],
            ["18446744073709551616"],
            ["１"],
        ):
            with self.subTest(owners=owners):
                with self.assertRaises(ValueError):
                    await reader.read_duel_context(
                        memory.read, 0x100000, owners, layout_id=reader.LAYOUT_ID
                    )
        with self.assertRaises(ValueError):
            await reader.read_duel_context(
                memory.read, 0, ["1"], layout_id=reader.LAYOUT_ID
            )
        with self.assertRaises(ValueError):
            await reader.read_duel_context(
                memory.read, 0x100000, ["1"], layout_id="archived-wizwalker"
            )
        self.assertFalse(memory.calls)


if __name__ == "__main__":
    unittest.main()
