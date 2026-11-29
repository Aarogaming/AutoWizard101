"""Offline tests for replay_decision_tuner + replay_scorecard integration."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parents[1]
if str(TOOLS) not in sys.path:
    sys.path.insert(0, str(TOOLS))

from replay_decision_tuner import (  # noqa: E402
    build_scorecard_report,
    evaluate_weight_candidates,
    load_decision_records,
    rank_candidates,
)
from replay_scorecard import score_report  # noqa: E402


def _sample_records() -> list[dict]:
    return [
        {
            "schema_version": 1,
            "decision_id": "dec-1",
            "game_id": "w101",
            "snapshot_revision": 10,
            "pack_revision": "w101-v1.0.0",
            "candidates": [
                {
                    "action_id": "cast.aoe",
                    "target_id": "all",
                    "eligible": True,
                    "ineligibility_reason": None,
                    "features": {
                        "damage": {"state": "known", "value": 400.0},
                        "pip_cost": {"state": "known", "value": 4.0},
                    },
                    "predicted_score": 1.0,
                },
                {
                    "action_id": "cast.single",
                    "target_id": "boss",
                    "eligible": True,
                    "ineligibility_reason": None,
                    "features": {
                        "damage": {"state": "known", "value": 150.0},
                        "pip_cost": {"state": "known", "value": 1.0},
                    },
                    "predicted_score": 0.5,
                },
                {
                    "action_id": "cast.locked",
                    "target_id": "boss",
                    "eligible": False,
                    "ineligibility_reason": "insufficient_pips",
                    "features": {
                        "damage": {"state": "known", "value": 9999.0},
                    },
                    "predicted_score": 99.0,
                },
            ],
            "weights": {"damage": 0.01, "pip_cost": -2.0},
            "recommended_action_id": "cast.single",
            "actual_action_id": "cast.aoe",
            "was_user_override": True,
            "outcome": {
                "action_id": "cast.aoe",
                "label": "observed_verified",
                "succeeded": True,
                "summary": "Cleared mobs",
            },
        },
        {
            "schema_version": 1,
            "decision_id": "dec-2-unlabeled",
            "game_id": "w101",
            "snapshot_revision": 11,
            "pack_revision": "w101-v1.0.0",
            "candidates": [
                {
                    "action_id": "cast.blade",
                    "target_id": "self",
                    "eligible": True,
                    "ineligibility_reason": None,
                    "features": {"damage": {"state": "unknown"}},
                    "predicted_score": 0.2,
                }
            ],
            "weights": {"damage": 1.0},
            "recommended_action_id": "cast.blade",
            "actual_action_id": None,
            "was_user_override": False,
            "outcome": None,
        },
    ]


class ReplayDecisionTunerTests(unittest.TestCase):
    def test_eligibility_strictly_gates_ineligible_high_score_candidates(self):
        rec = _sample_records()[0]
        chosen = rank_candidates(rec["candidates"], {"damage": 1.0})
        self.assertEqual(chosen, "cast.aoe")

    def test_loads_session_jsonl_and_produces_valid_scorecard_v1(self):
        records = _sample_records()
        with tempfile.TemporaryDirectory() as td:
            log = Path(td) / "session.jsonl"
            lines = [
                json.dumps({"kind": "domain_event", "sequence": 1}),
                json.dumps({"kind": "decision_record", "record": records[0]}),
                json.dumps({"kind": "decision_record", "record": records[1]}),
            ]
            log.write_text("\n".join(lines) + "\n", encoding="utf-8")
            loaded = load_decision_records(log)
            self.assertEqual(len(loaded), 2)

            report = build_scorecard_report(loaded)
            scored = score_report(
                report, min_labeled_cases=1, min_labeled_coverage=0.5, min_accuracy=0.0
            )
            self.assertEqual(scored["scoredCases"], 1)
            self.assertEqual(scored["unscoredCases"], 1)
            self.assertEqual(scored["counterfactualCases"], 0)

    def test_counterfactual_weight_comparison_separates_verified_agreement(self):
        records = _sample_records()
        evals = evaluate_weight_candidates(
            records,
            {
                "conservative_pips": {"damage": 0.001, "pip_cost": -1.0},
                "damage_priority": {"damage": 0.01, "pip_cost": -0.2},
            },
        )
        self.assertEqual(evals["conservative_pips"]["verifiedAgreement"], 0)
        self.assertEqual(evals["conservative_pips"]["scorecard"]["accuracyOnLabeledCases"], 0.0)
        self.assertEqual(evals["damage_priority"]["verifiedAgreement"], 1)
        self.assertEqual(evals["damage_priority"]["verifiedAgreementRate"], 1.0)
        self.assertEqual(evals["damage_priority"]["scorecard"]["accuracyOnLabeledCases"], 1.0)
        # dec-2 is unlabeled and diverges -> marked counterfactual; dec-1 is scored against verified truth
        self.assertEqual(
            evals["conservative_pips"]["scorecard"]["counterfactualCases"], 1
        )


if __name__ == "__main__":
    unittest.main()
