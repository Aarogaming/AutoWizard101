"""Synthetic rooted-object layouts only; no game/process access."""

import struct
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_w101_combat_reader import Memory

from w101_verify_memory_outbound import verify_memory_outbound


class VerifyMemoryOutboundTests(unittest.IsolatedAsyncioTestCase):
    async def test_in_zone_state_is_usable(self):
        memory = Memory()
        address = memory.typed("GameClient")
        memory.pack(address + 0x215B0, "<i", 6)
        result = await verify_memory_outbound(memory.read, address)
        self.assertTrue(result.usable)
        self.assertEqual(result.state_name, "in-zone")
        self.assertIsNone(result.reason)
        self.assertIn("in-zone", result.message)

    async def test_afk_disconnected_state_is_usable_too(self):
        # Usable means "the read and type check succeeded", not "the player is active".
        memory = Memory()
        address = memory.typed("GameClient")
        memory.pack(address + 0x215B0, "<i", 12)
        result = await verify_memory_outbound(memory.read, address)
        self.assertTrue(result.usable)
        self.assertEqual(result.state_name, "afk-disconnected")

    async def test_unknown_state_code_is_still_usable_with_a_fallback_name(self):
        memory = Memory()
        address = memory.typed("GameClient")
        memory.pack(address + 0x215B0, "<i", 999)
        result = await verify_memory_outbound(memory.read, address)
        self.assertTrue(result.usable)
        self.assertEqual(result.state_name, "unknown-999")

    async def test_wrong_type_stub_is_rejected_not_usable(self):
        memory = Memory()
        address = memory.typed("SomeOtherClass")
        memory.pack(address + 0x215B0, "<i", 6)
        result = await verify_memory_outbound(memory.read, address)
        self.assertFalse(result.usable)
        self.assertEqual(result.reason, "type-mismatch")
        self.assertIn("rejected", result.message)

    async def test_an_invalid_address_is_rejected_not_raised(self):
        memory = Memory()
        result = await verify_memory_outbound(memory.read, 1)
        self.assertFalse(result.usable)
        self.assertEqual(result.reason, "invalid-pointer")

    async def test_a_read_failure_is_rejected_not_raised(self):
        memory = Memory()
        address = memory.typed("GameClient")

        async def failing_read(addr, count):
            raise ConnectionError("process exited")

        result = await verify_memory_outbound(failing_read, address)
        self.assertFalse(result.usable)
        self.assertEqual(result.reason, "read-failed")


if __name__ == "__main__":
    unittest.main()
