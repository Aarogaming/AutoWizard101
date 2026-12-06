#!/usr/bin/env python
"""Offline counterfactual weight tuner & replay-scorecard-v1 builder.

Consumes JSONL session logs emitted by MaelstromSessionRecorder (kind == "decision_record")
and evaluates candidate feature weight vectors without contacting a live game.

Hard Eligibility (candidate.eligible == True) is always strictly separated from soft
Ranking Weights. Unlabeled decisions omit ``expectedAction`` so replay_scorecard.py
counts them as ``unscored``; candidate weight re-evaluations that diverge from observed
plays are marked ``counterfactual: true`` with ``outcome: "unknown"``.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

from replay_scorecard import SCHEMA_VERSION, score_report  # noqa: E402


def load_decision_records(jsonl_path: Path) -> list[dict[str, Any]]:
    """Load all v1 decision_record entries from a MaelstromSessionRecorder JSONL log."""
    records: list[dict[str, Any]] = []
    for raw_line in jsonl_path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line:
            continue
        envelope = json.loads(line)
        if envelope.get("kind") == "decision_record" and isinstance(
            envelope.get("record"), dict
        ):
            records.append(envelope["record"])
        elif envelope.get("schema_version") == 1 and "decision_id" in envelope:
            records.append(envelope)
    return records


def rank_candidates(
    candidates: list[dict[str, Any]], weights: dict[str, float]
) -> str | None:
    """Return the highest-scoring eligible action_id under ``weights``, or None to withhold."""
    best_action: str | None = None
    best_score: float | None = None

    for cand in candidates:
        if not cand.get("eligible", False):
            continue
        action_id = cand.get("action_id")
        if not isinstance(action_id, str) or not action_id.strip():
            continue
        features = cand.get("features") or {}
        score = 0.0
        for fname, weight in weights.items():
            fval = features.get(fname)
            if isinstance(fval, dict) and fval.get("state") == "known":
                val = fval.get("value")
                if isinstance(val, (int, float)):
                    score += float(val) * float(weight)
        if best_score is None or score > best_score:
            best_score = score
            best_action = action_id

    return best_action


def build_scorecard_report(
    records: list[dict[str, Any]],
    candidate_weights: dict[str, float] | None = None,
    *,
    source: str = "replay_decision_tuner",
) -> dict[str, Any]:
    """Convert DecisionRecords into a canonical replay-scorecard-v1 report."""
    cases: list[dict[str, Any]] = []
    snapshot_rev: str | None = None
    pack_rev: str | None = None

    for idx, rec in enumerate(records):
        decision_id = str(rec.get("decision_id") or f"dec-{idx}")
        if snapshot_rev is None and rec.get("snapshot_revision") is not None:
            snapshot_rev = str(rec["snapshot_revision"])
        if pack_rev is None and isinstance(rec.get("pack_revision"), str):
            pack_rev = rec["pack_revision"]

        weights = (
            candidate_weights
            if candidate_weights is not None
            else (rec.get("weights") or {})
        )
        candidates = rec.get("candidates") or []
        recommended = (
            rank_candidates(candidates, weights)
            if candidate_weights is not None
            else rec.get("recommended_action_id")
        )
        actual = rec.get("actual_action_id")
        was_override = bool(rec.get("was_user_override", False))
        outcome_obj = rec.get("outcome") or {}
        outcome_label = outcome_obj.get("label")
        succeeded = outcome_obj.get("succeeded")

        has_verified_truth = (
            outcome_label == "observed_verified"
            and succeeded is True
            and actual is not None
        )
        # Only predictions on unverified plays that diverge from observed action are counterfactual.
        # Verified-truth cases are scored directly so wrong weight predictions reduce accuracy.
        is_counterfactual = (
            candidate_weights is not None
            and not has_verified_truth
            and recommended != actual
        )
        if is_counterfactual:
            outcome = "unknown"
        elif outcome_label == "observed_verified" and actual is not None:
            outcome = "verified" if succeeded is not False else "failed"
        else:
            outcome = "unknown"

        case: dict[str, Any] = {
            "id": decision_id,
            "encounterId": str(rec.get("game_id") or "unknown"),
            "recommendedAction": recommended,
            "actualAction": actual,
            "override": was_override,
            "outcome": outcome,
            "counterfactual": is_counterfactual,
        }
        if has_verified_truth:
            case["expectedAction"] = actual

        cases.append(case)

    return {
        "schemaVersion": SCHEMA_VERSION,
        "source": source,
        "snapshotRevision": snapshot_rev,
        "packRevision": pack_rev,
        "cases": cases,
    }


def evaluate_weight_candidates(
    records: list[dict[str, Any]],
    weight_sets: dict[str, dict[str, float]],
    *,
    min_labeled_cases: int = 1,
    min_labeled_coverage: float = 0.0,
    min_accuracy: float = 0.0,
) -> dict[str, Any]:
    """Evaluate multiple named weight candidates against the same DecisionRecord corpus."""
    results: dict[str, Any] = {}
    for name, weights in weight_sets.items():
        report = build_scorecard_report(
            records, candidate_weights=weights, source=f"tuner:{name}"
        )
        scored = score_report(
            report,
            min_labeled_cases=min_labeled_cases,
            min_labeled_coverage=min_labeled_coverage,
            min_accuracy=min_accuracy,
        )
        agreement = 0
        eligible_verified = 0
        for rec in records:
            out = rec.get("outcome") or {}
            actual = rec.get("actual_action_id")
            if (
                out.get("label") == "observed_verified"
                and out.get("succeeded") is True
                and actual is not None
            ):
                eligible_verified += 1
                if rank_candidates(rec.get("candidates") or [], weights) == actual:
                    agreement += 1
        results[name] = {
            "weights": weights,
            "verifiedAgreement": agreement,
            "verifiedTotal": eligible_verified,
            "verifiedAgreementRate": (
                round(agreement / eligible_verified, 4) if eligible_verified else None
            ),
            "scorecard": scored,
        }
    return results


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Build a replay-scorecard-v1 report from MaelstromSessionRecorder JSONL."
    )
    parser.add_argument("session_jsonl", type=Path, help="Path to session JSONL log")
    parser.add_argument(
        "--weights-json",
        type=Path,
        default=None,
        help="Optional JSON file mapping feature names to candidate weights",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=None,
        help="Optional path to write replay-scorecard-v1 JSON report",
    )
    args = parser.parse_args(argv)

    records = load_decision_records(args.session_jsonl)
    weights = (
        json.loads(args.weights_json.read_text(encoding="utf-8"))
        if args.weights_json is not None
        else None
    )
    report = build_scorecard_report(records, candidate_weights=weights)
    if args.output is not None:
        args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    else:
        print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
