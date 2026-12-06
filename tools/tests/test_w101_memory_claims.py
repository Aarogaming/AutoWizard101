"""Synthetic lifecycle dicts only; no live game or memory access."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import w101_memory_claims as mc

# The exact wire string the C# test W101ChannelClaimsTests.PythonWireFormat_Parses expects. If this
# changes, change the C# literal too: it is the cross-language contract.
WIRE = (
    '[{"channel":"memory.lifecycle","confidence":0.8,"dependencies":["memory.gameclient-state-offset"],'
    '"fact":"client.loading","observedAtMs":1000,"value":"false"}]'
)


class MemoryClaimsTests(unittest.TestCase):
    def test_in_zone_is_not_loading(self):
        claim = mc.lifecycle_claim({"stateName": "in-zone"}, 1000)
        self.assertEqual(claim["value"], "false")
        self.assertEqual(claim["fact"], "client.loading")
        self.assertEqual(claim["channel"], "memory.lifecycle")

    def test_loading_and_zone_transition_are_loading(self):
        for name in ("loading", "zone-transition"):
            self.assertEqual(
                mc.lifecycle_claim({"stateName": name}, 5)["value"], "true"
            )

    def test_ambiguous_states_give_no_opinion(self):
        for name in (
            "select",
            "login",
            "character-select",
            "reconnecting",
            "not-admitted",
            "afk-disconnected",
            "unknown-99",
        ):
            self.assertIsNone(mc.lifecycle_claim({"stateName": name}, 5), name)

    def test_bad_inputs_are_rejected_not_defaulted(self):
        with self.assertRaises(TypeError):
            mc.lifecycle_claim("in-zone", 5)
        with self.assertRaises(ValueError):
            mc.lifecycle_claim({}, 5)
        with self.assertRaises(ValueError):
            mc.lifecycle_claim({"stateName": "in-zone"}, -1)
        with self.assertRaises(ValueError):
            mc.lifecycle_claim({"stateName": "in-zone"}, True)
        with self.assertRaises(ValueError):
            mc.lifecycle_claim({"stateName": "in-zone"}, 1.5)

    def test_wire_format_matches_the_csharp_contract(self):
        claim = mc.lifecycle_claim({"stateName": "in-zone"}, 1000)
        self.assertEqual(mc.claims_json([claim, None]), WIRE)

    def test_dependencies_are_a_copy(self):
        claim = mc.lifecycle_claim({"stateName": "in-zone"}, 1)
        claim["dependencies"].append("x")
        self.assertEqual(mc.DEPENDENCIES, ["memory.gameclient-state-offset"])


if __name__ == "__main__":
    unittest.main()
