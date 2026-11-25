"""Synthetic decompile text only; no live Ghidra project or game access."""

from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from w101_update_hash_pipeline import build_update_hash_report, main

NEW_HASH = "1234" * 16
OLD_HASH = "abcd" * 16


def function(cls, method, address, body="  return 1;\n"):
    return f"// --- {cls}::{method} @ {address}  sig=undefined8 {method}(void) ---\n\n{body}\n\n"


class UpdateHashPipelineTests(unittest.TestCase):
    def test_everything_matched_recommends_promotion_candidate(self):
        old = function("A", "Stable", "1000000", "  return 1;\n")
        new = function("A", "Stable", "9000000", "  return 1;\n")
        report = build_update_hash_report(NEW_HASH, OLD_HASH, old, new)
        self.assertEqual(report.pending, [])
        self.assertTrue(report.safe_to_review)
        self.assertIn(("A", "Stable"), report.carries_over)
        self.assertIn("strong candidate", report.recommendation)
        self.assertIn(NEW_HASH, report.recommendation)

    def test_a_changed_function_blocks_promotion_but_is_still_reviewable(self):
        old = function("A", "Stable", "1000000", "  return 1;\n") + function(
            "A", "Changed", "2000000", "  return *(int*)(this+4);\n"
        )
        new = function("A", "Stable", "9000000", "  return 1;\n") + function(
            "A", "Changed", "3000000", "  return *(int*)(this+8);\n"
        )
        report = build_update_hash_report(NEW_HASH, OLD_HASH, old, new)
        self.assertEqual(len(report.pending), 1)
        self.assertEqual(report.pending[0].classification, "candidate")
        self.assertTrue(report.safe_to_review)
        self.assertIn(("A", "Stable"), report.carries_over)
        self.assertNotIn(("A", "Changed"), report.carries_over)
        self.assertIn("Gate-1", report.recommendation)
        self.assertIn("1 function(s) (1 changed, 0 removed)", report.recommendation)

    def test_a_removed_function_also_blocks_promotion(self):
        old = function("A", "Gone", "1000000")
        new = function("A", "Different", "2000000")
        report = build_update_hash_report(NEW_HASH, OLD_HASH, old, new)
        reasons = {f.classification for f in report.pending}
        self.assertIn("removed", reasons)
        self.assertFalse(report.carries_over)

    def test_empty_decompile_input_is_flagged_not_silently_clean(self):
        report = build_update_hash_report(NEW_HASH, OLD_HASH, "", "")
        self.assertEqual(report.pending, [])
        self.assertFalse(report.safe_to_review)
        self.assertIn("unrecognized export format", report.recommendation)

    def test_never_writes_anything_it_only_returns_a_report(self):
        # The whole point: nothing here is a side effect. Calling it twice with the same
        # input gives the same answer, because there is no allowlist for it to mutate.
        old = function("A", "Stable", "1000000")
        new = function("A", "Stable", "9000000")
        first = build_update_hash_report(NEW_HASH, OLD_HASH, old, new)
        second = build_update_hash_report(NEW_HASH, OLD_HASH, old, new)
        self.assertEqual(first, second)

    def test_main_returns_nonzero_when_review_is_pending(self):
        with tempfile.TemporaryDirectory() as tmp:
            old_path = Path(tmp) / "old.c"
            new_path = Path(tmp) / "new.c"
            old_path.write_text(
                function("A", "Changed", "1000000", "  return 1;\n"), encoding="utf-8"
            )
            new_path.write_text(
                function("A", "Changed", "2000000", "  return 2;\n"), encoding="utf-8"
            )
            self.assertEqual(main(NEW_HASH, OLD_HASH, str(old_path), str(new_path)), 1)

    def test_main_returns_zero_when_everything_matches(self):
        with tempfile.TemporaryDirectory() as tmp:
            old_path = Path(tmp) / "old.c"
            new_path = Path(tmp) / "new.c"
            body = function("A", "Stable", "1000000", "  return 1;\n")
            old_path.write_text(body, encoding="utf-8")
            new_path.write_text(body, encoding="utf-8")
            self.assertEqual(main(NEW_HASH, OLD_HASH, str(old_path), str(new_path)), 0)


if __name__ == "__main__":
    unittest.main()
