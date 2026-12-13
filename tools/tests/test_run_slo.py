"""SLO/canary tests from synthetic saved-run evidence (no live data)."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from run_slo import canary, load_evidence, score  # noqa: E402


def good(n=20):
    return [
        {
            "kind": "watch",
            "cleanupConfirmed": True,
            "hookRestored": True,
            "inputCount": 0,
            "goalVerified": True,
            "recoveryCount": 0,
        }
        for _ in range(n)
    ]


class RunSloTests(unittest.TestCase):
    def test_empty_evidence_never_passes(self):
        result = score([])
        self.assertFalse(result["pass"])
        self.assertFalse(result["sufficient"])

    def test_good_evidence_passes_after_minimum(self):
        result = score(good(20))
        self.assertTrue(result["pass"])
        self.assertTrue(result["sufficient"])
        self.assertEqual(result["slos"]["cleanup_confirmed"]["rate"], 1.0)

    def test_missing_fields_count_as_failure(self):
        result = score(good(20) + [{}])
        self.assertFalse(result["pass"])
        self.assertLess(result["slos"]["cleanup_confirmed"]["rate"], 1.0)

    def test_look_and_act_input_counts(self):
        evidence = good(20) + [
            {
                "kind": "act",
                "inputCount": 3,
                "cleanupConfirmed": True,
                "hookRestored": True,
                "goalVerified": True,
                "recoveryCount": 0,
            }
        ]
        self.assertTrue(score(evidence)["pass"])

    def test_canary_holds_and_promotes(self):
        base = score(good(30))
        self.assertEqual(
            canary(base, score(good(2)), "v2", "v1")["reason"],
            "insufficient-candidate-samples",
        )
        bad = score([dict(row, goalVerified=False) for row in good(25)])
        self.assertEqual(
            canary(base, bad, "v2", "v1")["reason"], "candidate-slo-failed"
        )
        regressed = score([dict(row, goalVerified=False) for row in good(1)] + good(24))
        self.assertEqual(
            canary(base, regressed, "v2", "v1")["reason"], "goal-completion-regression"
        )
        promoted = canary(base, score(good(25)), "v2", "v1")
        self.assertEqual(promoted["decision"], "promote-candidate")
        self.assertEqual(promoted["rollbackTo"], "v1")

    def test_load_json_and_jsonl(self):
        with tempfile.TemporaryDirectory() as tmp:
            array = Path(tmp) / "a.json"
            array.write_text(json.dumps(good(2)), encoding="utf-8")
            lines = Path(tmp) / "b.jsonl"
            lines.write_text(
                "\n".join(json.dumps(r) for r in good(2)), encoding="utf-8"
            )
            self.assertEqual(len(load_evidence(array)), 2)
            self.assertEqual(len(load_evidence(lines)), 2)


if __name__ == "__main__":
    unittest.main()
