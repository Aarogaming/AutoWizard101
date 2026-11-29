import json
from pathlib import Path
import tempfile
import unittest

from tools.audit_combat_turn_receipts import audit_runs


class CombatTurnReceiptAuditTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def write_turn(self, *, verified=False, action=None, round_number=5):
        path = self.root / "combat-turn.json"
        opening = self.root / "combat-observation-000.json"
        opening.write_text(
            json.dumps(
                {"Id": "opening", "Phase": 2, "Round": 4, "EncounterId": "duel"}
            ),
            encoding="utf-8",
        )
        observation = self.root / "combat-observation-001.json"
        observation.write_text(
            json.dumps(
                {
                    "Id": "fresh",
                    "Phase": 2,
                    "Round": round_number,
                    "EncounterId": "duel",
                    "ActionObserved": action,
                }
            ),
            encoding="utf-8",
        )
        path.write_text(
            json.dumps(
                {
                    "schemaVersion": 2,
                    "openingSnapshotId": "opening",
                    "roundAdvanced": True,
                    "actionVerified": verified,
                    "verifiedAction": action,
                    "reason": (
                        "verified"
                        if verified
                        else "combat-next-round-observed-action-unverified"
                    ),
                    "events": [
                        {
                            "kind": "observation",
                            "Id": "opening",
                            "Phase": 2,
                            "Round": 4,
                            "file": opening.name,
                        },
                        {
                            "kind": "input-receipt",
                            "receipt": {"Accepted": True, "InputReleased": True},
                        },
                        {
                            "kind": "observation",
                            "Id": "fresh",
                            "Phase": 2,
                            "Round": 5,
                            "file": observation.name,
                        },
                    ],
                }
            ),
            encoding="utf-8",
        )

    def test_advancing_a_round_does_not_count_as_a_verified_action(self):
        self.write_turn()
        result = audit_runs([self.root])
        self.assertEqual(1, result["summary"]["advanced_rounds"])
        self.assertEqual(1, result["summary"]["turns_with_released_input"])
        self.assertEqual(0, result["summary"]["verified_actions"])

    def test_verified_action_has_a_matching_observation(self):
        self.write_turn(
            verified=True, action={"Round": 4, "ActorSubjectId": "player", "Outcome": 0}
        )
        self.assertEqual(1, audit_runs([self.root])["summary"]["verified_actions"])

    def test_verified_action_without_observation_is_rejected(self):
        self.write_turn(verified=True)
        with self.assertRaisesRegex(ValueError, "missing its input or observation"):
            audit_runs([self.root])

    def test_mismatched_snapshot_round_is_rejected(self):
        self.write_turn(round_number=6)
        with self.assertRaisesRegex(ValueError, "observation disagree"):
            audit_runs([self.root])

    def test_duplicate_run_paths_are_rejected(self):
        self.write_turn()
        with self.assertRaisesRegex(ValueError, "Overlapping"):
            audit_runs([self.root, self.root])

    def test_round_advance_without_the_next_planning_snapshot_is_rejected(self):
        self.write_turn()
        path = self.root / "combat-turn.json"
        receipt = json.loads(path.read_text(encoding="utf-8"))
        receipt["events"].pop()
        path.write_text(json.dumps(receipt), encoding="utf-8")
        with self.assertRaisesRegex(
            ValueError, "missing consecutive planning evidence"
        ):
            audit_runs([self.root])
