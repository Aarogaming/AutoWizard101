"""Second-game pack slice from saved owner replay — offline, no live proof."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from diego_game_pack import build, proposals, state_for  # noqa: E402
from game_packs import load_pack, propose_for_observation  # noqa: E402


def replay_doc():
    return {
        "sourceReceipt": ".local/diego-shared-burst-20261122-002744/visit.json",
        "training": [
            {"label": "Diego", "box": [1, 2, 3, 4]},
            {"label": "Barrel", "box": [5, 6, 7, 8]},
        ],
        "heldOut": [
            {"diegoOK": True, "barrelOK": False},
            {"diegoOK": False, "barrelOK": True},
        ],
    }


class DiegoGamePackTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.path = Path(self.directory.name) / "replay.json"
        self.path.write_text(json.dumps(replay_doc()), encoding="utf-8")

    def test_pack_validates_and_actions_are_documented(self):
        pack = build(self.path)
        self.assertEqual(pack["schema_version"], 2)
        self.assertEqual(pack["game_id"], "dueling-diego")
        self.assertEqual(
            [action["key"] for action in pack["actions"]], ["A", "S", "D", "W"]
        )
        self.assertTrue(all(action["duration_ms"] <= 200 for action in pack["actions"]))
        self.assertEqual(
            {state_for("Diego"), state_for("Barrel")},
            {skill["when"]["state"] for skill in pack["skills"]},
        )

    def test_pack_survives_disk_roundtrip(self):
        pack = build(self.path)
        output = Path(self.directory.name) / "pack.json"
        output.write_text(json.dumps(pack), encoding="utf-8")
        self.assertEqual(load_pack(output)["pack_id"], pack["pack_id"])

    def test_proposals_from_held_out_observations(self):
        pack = build(self.path)
        result = proposals(pack, replay_doc()["heldOut"])
        self.assertEqual(len(result), 2)
        self.assertEqual(result[0]["resolved_action"]["key"], "S")
        self.assertEqual(result[1]["resolved_action"]["key"], "W")
        self.assertEqual(propose_for_observation(pack, {"state": "unknown"}), [])

    def test_empty_replay_rejected(self):
        self.path.write_text(json.dumps({"training": []}), encoding="utf-8")
        with self.assertRaises(ValueError):
            build(self.path)


if __name__ == "__main__":
    unittest.main()
