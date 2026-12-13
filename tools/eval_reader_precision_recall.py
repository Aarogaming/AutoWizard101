#!/usr/bin/env python
"""eval_reader_precision_recall.py — G5 Q3: per-class precision/recall harness.

Scores saved reader outputs against golden labels, offline and read-only. Readers
(w101_ui_tree / pose / combat, Diego, ...) run elsewhere; this harness consumes their
saved predictions so no live client is needed. Negative/unknown classes (G5 Q2) are
scored like any other class; a missing/null prediction is an abstention (a miss when a
golden label exists, never a false positive).

Sample shape (JSON array or JSONL): {"id": "...", "expected": "<label>", "predicted": "<label>|null"}
Usage: python tools/eval_reader_precision_recall.py <samples.json|jsonl>
See docs/G5_NEGATIVES_DATASET_START.md.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path


def score(samples: list[dict]) -> dict:
    """Per-class tp/fp/fn + precision/recall/f1, abstentions and macro averages."""
    return _score_internal(samples, allow_unlabeled=False)


def score_with_unlabeled(samples: list[dict]) -> dict:
    """Score labeled samples while explicitly reporting unlabeled samples as `unscored`."""
    return _score_internal(samples, allow_unlabeled=True)


def _score_internal(samples: list[dict], *, allow_unlabeled: bool) -> dict:
    classes: dict[str, dict[str, int]] = {}
    abstained = 0
    unscored = 0
    scored_count = 0
    for sample in samples:
        expected = sample.get("expected")
        predicted = sample.get("predicted")
        if expected is None:
            if not allow_unlabeled:
                raise ValueError(
                    "Sample missing golden label: "
                    + json.dumps(sample, ensure_ascii=False)
                )
            unscored += 1
            continue
        scored_count += 1
        if predicted is None:
            abstained += 1
        for label in {expected, predicted} - {None}:
            classes.setdefault(label, {"tp": 0, "fp": 0, "fn": 0})
        if predicted == expected:
            classes[expected]["tp"] += 1
        else:
            classes[expected]["fn"] += 1
            if predicted is not None:
                classes[predicted]["fp"] += 1

    def ratio(numerator: int, denominator: int) -> float | None:
        return numerator / denominator if denominator else None

    per_class = {}
    for label in sorted(classes):
        counts = classes[label]
        precision = ratio(counts["tp"], counts["tp"] + counts["fp"])
        recall = ratio(counts["tp"], counts["tp"] + counts["fn"])
        f1 = (
            2 * precision * recall / (precision + recall)
            if precision is not None and recall is not None and precision + recall
            else 0.0 if precision is not None and recall is not None else None
        )
        per_class[label] = {
            **counts,
            "precision": precision,
            "recall": recall,
            "f1": f1,
        }
    precisions = [
        c["precision"] for c in per_class.values() if c["precision"] is not None
    ]
    recalls = [c["recall"] for c in per_class.values() if c["recall"] is not None]
    total = len(samples)
    return {
        "samples": total,
        "scored": scored_count,
        "unscored": unscored,
        "labeled_coverage": (scored_count / total) if total else None,
        "abstained": abstained,
        "classes": per_class,
        "macro_precision": (sum(precisions) / len(precisions) if precisions else None),
        "macro_recall": (sum(recalls) / len(recalls) if recalls else None),
        "scope": "Saved predictions vs golden labels only; not a live reader run or a gameplay outcome.",
    }


def load_samples(path: Path) -> list[dict]:
    text = path.read_text(encoding="utf-8").strip()
    if not text:
        return []
    if text.startswith("["):
        samples = json.loads(text)
        if not isinstance(samples, list):
            raise ValueError("Expected a JSON array of samples.")
        return samples
    return [json.loads(line) for line in text.splitlines() if line.strip()]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "samples", help="JSON array or JSONL of {id, expected, predicted} samples"
    )
    parser.add_argument(
        "--allow-unlabeled",
        action="store_true",
        help="Count samples missing golden labels as unscored rather than failing",
    )
    args = parser.parse_args()
    path = Path(args.samples)
    if not path.is_file():
        print("ERROR: samples file not found: " + str(path), file=sys.stderr)
        return 2
    try:
        samples = load_samples(path)
        result = (
            score_with_unlabeled(samples) if args.allow_unlabeled else score(samples)
        )
    except (ValueError, json.JSONDecodeError) as error:
        print("ERROR: invalid samples: " + str(error), file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
