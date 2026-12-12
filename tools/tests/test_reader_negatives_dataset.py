"""G5 Q2 negatives/unknowns starter dataset validated offline (synthetic, not measured)."""

import json
from pathlib import Path
import re
import sys
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from eval_reader_precision_recall import score

FIXTURES = TOOLS / "fixtures" / "reader_negatives" / "v1"
# Expected labels preserve source vocabularies exactly (JobFactCatalog IDs are camelCase).
LABEL = re.compile(r"^[a-zA-Z0-9][a-zA-Z0-9-]{0,63}$")
DOMAIN = re.compile(r"^[a-z0-9][a-z0-9-]{0,63}$")


def load():
    manifest = json.loads((FIXTURES / "manifest.json").read_text(encoding="utf-8"))
    samples = [
        json.loads(line)
        for line in (FIXTURES / "samples.jsonl")
        .read_text(encoding="utf-8")
        .splitlines()
        if line.strip()
    ]
    return manifest, samples


class ReaderNegativesDatasetTests(unittest.TestCase):
    def test_manifest_counts_and_provenance(self):
        manifest, samples = load()
        self.assertTrue(manifest["syntheticOnly"])
        self.assertEqual(manifest["samples"], len(samples))
        self.assertEqual(len(samples), 16)
        for sample in samples:
            self.assertEqual(sample["source"], "synthetic-starter")
            self.assertTrue(LABEL.fullmatch(sample["expected"]))
            self.assertTrue(DOMAIN.fullmatch(sample["domain"]))
        self.assertEqual(len({s["id"] for s in samples}), len(samples))

    def test_every_domain_covers_positive_negative_unknown(self):
        manifest, samples = load()
        self.assertEqual(
            set(manifest["domains"]), {"states", "objects", "actions", "outcomes"}
        )
        for domain in manifest["domains"]:
            rows = [s for s in samples if s["domain"] == domain]
            self.assertEqual(len(rows), manifest["samplesPerDomain"])
            labels = {s["expected"] for s in rows}
            self.assertIn("negative", labels)
            self.assertIn("unknown", labels)
            positives = labels - {"negative", "unknown"}
            self.assertTrue(positives)
            self.assertTrue(
                positives.issubset(set(manifest["domains"][domain]["positives"]))
            )

    def test_harness_scores_the_dataset_when_predictions_are_supplied(self):
        _, samples = load()
        # Synthetic predictions live in the test only; the fixture stays golden-only.
        predicted = [{**s, "predicted": s["expected"]} for s in samples]
        result = score(predicted)
        self.assertEqual(result["samples"], 16)
        self.assertEqual(result["macro_precision"], 1.0)
        self.assertEqual(result["macro_recall"], 1.0)

    def test_abstention_baseline_is_explicit(self):
        _, samples = load()
        result = score([{**s, "predicted": None} for s in samples])
        self.assertEqual(result["abstained"], 16)
        self.assertEqual(result["macro_recall"], 0.0)
        for counts in result["classes"].values():
            self.assertEqual(
                counts["fp"], 0
            )  # absence of prediction is never a false positive


if __name__ == "__main__":
    unittest.main()
