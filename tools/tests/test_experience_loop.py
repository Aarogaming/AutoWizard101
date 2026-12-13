"""Experience episode recording/scoring tests (offline, synthetic evidence only)."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from experience_loop import add_step, main, new_episode, score  # noqa: E402

BUILD = "a" * 64
TRACE = "b" * 32


def episode():
    result = new_episode("ep1", TRACE, BUILD, "v1")
    add_step(
        result, {"t_ms": 100, "phase": "observe", "influences": [], "note": "candidate"}
    )
    add_step(
        result,
        {
            "t_ms": 200,
            "phase": "dispatch",
            "command": {"turn": 1, "hold_ms": 50},
            "receipt": {"sent": True},
        },
    )
    result["terminal"] = {
        "cleanupConfirmed": True,
        "hookRestored": True,
        "goalVerified": True,
        "recoveryCount": 0,
    }
    return result


class ExperienceLoopTests(unittest.TestCase):
    def test_episode_validation_and_monotonic_steps(self):
        with self.assertRaises(ValueError):
            new_episode("ep", "short", BUILD, "v1")
        result = new_episode("ep1", TRACE, BUILD, "v1")
        add_step(result, {"t_ms": 100, "phase": "observe"})
        with self.assertRaises(ValueError):
            add_step(result, {"t_ms": 100, "phase": "dispatch"})
        with self.assertRaises(ValueError):
            add_step(result, {"t_ms": 200})

    def test_score_derives_slo_evidence(self):
        result = score(episode())
        self.assertTrue(result["qualified"])
        self.assertEqual(result["commands"], 1)
        self.assertEqual(result["turn_changes"], 1)
        evidence = result["slo_evidence"]
        self.assertTrue(evidence["cleanupConfirmed"] and evidence["hookRestored"])
        self.assertTrue(evidence["goalVerified"])
        self.assertEqual(evidence["inputCount"], 1)
        self.assertEqual(evidence["recoveryCount"], 0)

    def test_incomplete_episode_never_scores(self):
        partial = episode()
        partial["terminal"] = None
        self.assertFalse(score(partial)["qualified"])

    def test_cli_writes_scores(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "episodes.jsonl"
            path.write_text(json.dumps(episode()), encoding="utf-8")
            output = Path(tmp) / "scores.json"
            original = sys.argv
            try:
                sys.argv = [
                    "experience_loop.py",
                    "--episodes",
                    str(path),
                    "--output",
                    str(output),
                ]
                code = main()
            finally:
                sys.argv = original
            self.assertEqual(code, 0)
            self.assertTrue(json.loads(output.read_text())["episodes"])


if __name__ == "__main__":
    unittest.main()
