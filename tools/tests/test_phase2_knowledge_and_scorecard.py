"""Offline tests for unlabeled scorecard coverage (KnowledgeRevisionIndex moved to Rust knowledge_db.rs)."""

import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
sys.path.insert(0, str(TOOLS))

from eval_reader_precision_recall import score_with_unlabeled


class Phase2KnowledgeAndScorecardTests(unittest.TestCase):
    def test_unlabeled_frames_marked_unscored_with_coverage(self):
        samples = [
            {"expected": "menu", "predicted": "menu"},
            {"expected": None, "predicted": "menu"},
            {"expected": None, "predicted": "combat"},
        ]
        res = score_with_unlabeled(samples)
        self.assertEqual(res["samples"], 3)
        self.assertEqual(res["scored"], 1)
        self.assertEqual(res["unscored"], 2)
        self.assertAlmostEqual(res["labeled_coverage"], 1.0 / 3.0)
        self.assertEqual(res["classes"]["menu"]["precision"], 1.0)


if __name__ == "__main__":
    unittest.main()
