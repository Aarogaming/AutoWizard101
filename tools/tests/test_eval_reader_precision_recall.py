"""G5 Q3 P/R harness exercised with synthetic samples (not new research)."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from eval_reader_precision_recall import load_samples, main, score


class ReaderPrecisionRecallTests(unittest.TestCase):
    def test_perfect_predictions_score_one(self):
        result = score([{"expected": "menu", "predicted": "menu"}] * 3)
        self.assertEqual(result["classes"]["menu"]["precision"], 1.0)
        self.assertEqual(result["classes"]["menu"]["recall"], 1.0)
        self.assertEqual(result["classes"]["menu"]["f1"], 1.0)
        self.assertEqual(result["abstained"], 0)

    def test_false_positive_lowers_precision_not_recall(self):
        result = score(
            [
                {"expected": "menu", "predicted": "menu"},
                {"expected": "dialogue", "predicted": "menu"},
            ]
        )
        self.assertEqual(result["classes"]["menu"]["precision"], 0.5)
        self.assertEqual(result["classes"]["menu"]["recall"], 1.0)
        self.assertEqual(result["classes"]["dialogue"]["recall"], 0.0)
        self.assertIsNone(result["classes"]["dialogue"]["precision"])

    def test_abstention_is_a_miss_never_a_false_positive(self):
        result = score(
            [
                {"expected": "nativeIdle", "predicted": None},
                {"expected": "nativeIdle", "predicted": "nativeIdle"},
            ]
        )
        self.assertEqual(result["abstained"], 1)
        self.assertEqual(result["classes"]["nativeIdle"]["recall"], 0.5)
        self.assertEqual(result["classes"]["nativeIdle"]["precision"], 1.0)
        self.assertEqual(result["classes"]["nativeIdle"]["fp"], 0)

    def test_negative_and_unknown_classes_are_scored(self):
        result = score(
            [
                {"expected": "negative", "predicted": "negative"},
                {"expected": "unknown", "predicted": "menu"},
            ]
        )
        self.assertEqual(result["classes"]["negative"]["f1"], 1.0)
        self.assertEqual(result["classes"]["unknown"]["recall"], 0.0)
        self.assertEqual(result["classes"]["menu"]["fp"], 1)

    def test_empty_input_has_no_metrics(self):
        result = score([])
        self.assertEqual(result["samples"], 0)
        self.assertIsNone(result["macro_precision"])
        self.assertIsNone(result["macro_recall"])

    def test_missing_golden_label_rejected(self):
        with self.assertRaises(ValueError):
            score([{"predicted": "menu"}])

    def test_load_json_and_jsonl_and_cli(self):
        with tempfile.TemporaryDirectory() as temporary:
            array_path = Path(temporary) / "samples.json"
            array_path.write_text(
                json.dumps([{"expected": "menu", "predicted": "menu"}]),
                encoding="utf-8",
            )
            self.assertEqual(len(load_samples(array_path)), 1)
            jsonl_path = Path(temporary) / "samples.jsonl"
            jsonl_path.write_text(
                '{"expected": "menu", "predicted": null}\n', encoding="utf-8"
            )
            self.assertEqual(load_samples(jsonl_path)[0]["predicted"], None)
            argv = sys.argv
            try:
                sys.argv = ["eval_reader_precision_recall.py", str(array_path)]
                self.assertEqual(main(), 0)
                sys.argv = [
                    "eval_reader_precision_recall.py",
                    str(Path(temporary) / "missing.json"),
                ]
                self.assertEqual(main(), 2)
            finally:
                sys.argv = argv


if __name__ == "__main__":
    unittest.main()
