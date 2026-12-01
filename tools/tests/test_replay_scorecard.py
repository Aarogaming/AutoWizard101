"""Offline tests for tools/replay_scorecard.py."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
sys.path.insert(0, str(TOOLS))

from replay_scorecard import (  # noqa: E402
    AUDIT_CHAIN_GENESIS,
    SCHEMA_VERSION,
    ReportError,
    check_spc_drift,
    compare_ab_reports,
    main,
    render_aar_markdown,
    score_report,
    verify_audit_chain_jsonl,
)

MISSING = object()


def make_case(
    case_id: str,
    encounter_id: str,
    *,
    expected: object = MISSING,
    recommended: str | None = None,
    actual: str | None = None,
    override: bool = False,
    outcome: str = "unknown",
    counterfactual: bool = False,
) -> dict:
    case = {"id": case_id, "encounterId": encounter_id}
    if expected is not MISSING:
        case["expectedAction"] = expected
    case.update(
        {
            "recommendedAction": recommended,
            "actualAction": actual,
            "override": override,
            "outcome": outcome,
            "counterfactual": counterfactual,
        }
    )
    return case


def make_report(cases: list[dict]) -> dict:
    return {
        "schemaVersion": SCHEMA_VERSION,
        "source": "synthetic test",
        "snapshotRevision": "snap-test",
        "packRevision": "pack-test",
        "cases": cases,
    }


class ReplayScorecardTests(unittest.TestCase):
    def test_all_labeled_correct_passes(self) -> None:
        cases = [
            make_case(
                f"case-{index}",
                f"fight-{index % 2}",
                expected="fire-dragon",
                recommended="fire-dragon",
                actual="fire-dragon",
                outcome="verified",
            )
            for index in range(20)
        ]
        result = score_report(make_report(cases))

        self.assertEqual(result["status"], "PASS")
        self.assertEqual(result["reasons"], [])
        self.assertEqual(result["totalCases"], 20)
        self.assertEqual(result["observedCases"], 20)
        self.assertEqual(result["scoredCases"], 20)
        self.assertEqual(result["unscoredCases"], 0)
        self.assertEqual(result["labeledCoverage"], 1.0)
        self.assertEqual(result["distinctEncounterCount"], 2)
        self.assertEqual(result["correct"], 20)
        self.assertEqual(result["accuracyOnLabeledCases"], 1.0)
        self.assertEqual(result["verifiedOutcomes"], 20)
        self.assertTrue(result["provenanceComplete"])

    def test_unlabeled_cases_are_unscored_and_hold(self) -> None:
        cases = [
            make_case(
                "labeled",
                "fight-1",
                expected="a",
                recommended="a",
                actual="a",
                outcome="verified",
            )
        ]
        cases.extend(make_case(f"unlabeled-{index}", "fight-1") for index in range(99))
        result = score_report(make_report(cases))

        self.assertEqual(result["status"], "HOLD")
        self.assertEqual(result["scoredCases"], 1)
        self.assertEqual(result["unscoredCases"], 99)
        self.assertAlmostEqual(result["labeledCoverage"], 0.01)
        self.assertTrue(any("labeled cases" in reason for reason in result["reasons"]))
        self.assertTrue(
            any("labeled coverage" in reason for reason in result["reasons"])
        )

    def test_wrong_and_withheld_recommendations_are_scored(self) -> None:
        cases = [
            make_case(
                "wrong-action",
                "fight-1",
                expected="a",
                recommended="b",
                actual="b",
                outcome="unknown",
            ),
            make_case(
                "withheld-correct",
                "fight-1",
                expected=None,
                recommended=None,
                actual=None,
                outcome="n/a",
            ),
            make_case(
                "withheld-wrong",
                "fight-2",
                expected="a",
                recommended=None,
                actual=None,
                outcome="unknown",
            ),
            make_case(
                "acted-when-withhold-expected",
                "fight-2",
                expected=None,
                recommended="a",
                actual="a",
                outcome="unknown",
            ),
        ]
        result = score_report(
            make_report(cases),
            min_labeled_cases=4,
            min_labeled_coverage=1.0,
            min_accuracy=0.25,
        )

        self.assertEqual(result["status"], "PASS")
        self.assertEqual(result["scoredCases"], 4)
        self.assertEqual(result["correct"], 1)
        self.assertEqual(result["wrong"], 3)
        self.assertEqual(result["withheldCorrect"], 1)
        self.assertEqual(result["withheldWrong"], 1)
        self.assertEqual(result["accuracyOnLabeledCases"], 0.25)

    def test_missing_expected_action_is_unscored(self) -> None:
        result = score_report(
            make_report([make_case("no-label", "fight-1", recommended="a")]),
            min_labeled_cases=0,
            min_labeled_coverage=0.0,
        )

        self.assertEqual(result["status"], "HOLD")
        self.assertEqual(result["scoredCases"], 0)
        self.assertEqual(result["unscoredCases"], 1)
        self.assertIsNone(result["accuracyOnLabeledCases"])
        self.assertTrue(any("no labeled" in reason for reason in result["reasons"]))

    def test_counterfactual_cases_are_excluded_from_observed_metrics(self) -> None:
        cases = [
            make_case(
                "observed",
                "fight-1",
                expected="a",
                recommended="a",
                actual="a",
                outcome="verified",
            ),
            make_case(
                "counterfactual",
                "fight-9",
                expected="a",
                recommended="b",
                actual=None,
                outcome="n/a",
                counterfactual=True,
            ),
        ]
        result = score_report(
            make_report(cases),
            min_labeled_cases=1,
            min_labeled_coverage=1.0,
        )

        self.assertEqual(result["status"], "PASS")
        self.assertEqual(result["totalCases"], 2)
        self.assertEqual(result["observedCases"], 1)
        self.assertEqual(result["counterfactualCases"], 1)
        self.assertEqual(result["scoredCases"], 1)
        self.assertEqual(result["distinctEncounters"], ["fight-1"])
        self.assertEqual(result["verifiedOutcomes"], 1)

    def test_override_and_outcome_counts(self) -> None:
        cases = [
            make_case(
                "override",
                "fight-1",
                expected="a",
                recommended="a",
                actual="b",
                override=True,
                outcome="verified",
            ),
            make_case(
                "unknown",
                "fight-1",
                expected="a",
                recommended="a",
                actual="a",
                outcome="unknown",
            ),
            make_case(
                "failed",
                "fight-2",
                expected="a",
                recommended="a",
                actual="a",
                outcome="failed",
            ),
            make_case(
                "not-applicable",
                "fight-2",
                expected="a",
                recommended="a",
                actual="a",
                outcome="n/a",
            ),
        ]
        result = score_report(make_report(cases), min_labeled_cases=4)

        self.assertEqual(result["overrides"], 1)
        self.assertEqual(result["verifiedOutcomes"], 1)
        self.assertEqual(result["unknownOutcomes"], 1)
        self.assertEqual(result["failedOutcomes"], 1)
        self.assertEqual(result["naOutcomes"], 1)
        self.assertEqual(result["actualActionMissing"], 0)

    def test_malformed_reports_are_invalid(self) -> None:
        bad_reports = [
            {"schemaVersion": "wrong", "cases": []},
            {"schemaVersion": SCHEMA_VERSION},
            make_report([]),
            make_report(
                [
                    make_case("dup", "fight-1"),
                    make_case("dup", "fight-2"),
                ]
            ),
            make_report(
                [
                    make_case(
                        "bad-outcome",
                        "fight-1",
                        expected="a",
                        recommended="a",
                        outcome="maybe",
                    )
                ]
            ),
            make_report(
                [
                    make_case(
                        "verified-without-action",
                        "fight-1",
                        expected="a",
                        recommended="a",
                        actual=None,
                        outcome="verified",
                    )
                ]
            ),
            make_report(
                [
                    make_case(
                        "counterfactual-verified",
                        "fight-1",
                        expected="a",
                        recommended="a",
                        actual="a",
                        outcome="verified",
                        counterfactual=True,
                    )
                ]
            ),
        ]
        for index, report in enumerate(bad_reports):
            with self.subTest(index=index):
                with self.assertRaises(ReportError):
                    score_report(report)

    def test_cli_exit_codes_and_stdout_json(self) -> None:
        script = TOOLS / "replay_scorecard.py"
        valid_report = make_report(
            [
                make_case(
                    "case-1",
                    "fight-1",
                    expected="a",
                    recommended="a",
                    actual="a",
                    outcome="verified",
                )
            ]
        )

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "report.json"
            path.write_text(json.dumps(valid_report), encoding="utf-8")

            completed = subprocess.run(
                [
                    sys.executable,
                    str(script),
                    str(path),
                    "--min-labeled-cases",
                    "1",
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(completed.returncode, 0)
            payload = json.loads(completed.stdout)
            self.assertEqual(payload["status"], "PASS")
            self.assertEqual(completed.stderr, "")

            missing = subprocess.run(
                [sys.executable, str(script), str(Path(tmp) / "missing.json")],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(missing.returncode, 2)
            self.assertEqual(json.loads(missing.stdout)["status"], "INVALID")

    def test_main_returns_hold_for_labeled_accuracy_below_threshold(self) -> None:
        report = make_report(
            [
                make_case(
                    "wrong",
                    "fight-1",
                    expected="a",
                    recommended="b",
                    actual="b",
                    outcome="unknown",
                )
            ]
        )
        result = score_report(
            report, min_labeled_cases=1, min_labeled_coverage=1.0, min_accuracy=1.0
        )
        self.assertEqual(result["status"], "HOLD")

    def test_spc_drift_ablation_aar_and_synthetic_ui_perturbation_fuzzer(self) -> None:
        drift = check_spc_drift([0.95, 0.96, 0.94, 0.95], [0.70, 0.72, 0.68], sigma=3.0)
        self.assertTrue(drift["drift"])
        self.assertGreater(drift["zScore"], 3.0)

        stable = check_spc_drift([0.95, 0.96, 0.94, 0.95], [0.95, 0.95], sigma=3.0)
        self.assertFalse(stable["drift"])

        # Synthetic UI perturbation fuzzer matrix (DPI, aspect ratio, vignette, +/-3px drift)
        perturbations = [
            ("dpi-150", "confirm"),
            ("aspect-21-9", "confirm"),
            ("low-hp-vignette", "confirm"),
            ("jitter-3px", "confirm"),
        ] * 5
        cases = [
            make_case(
                f"ui-{idx}-{tag}",
                f"ui-{tag}",
                expected=action,
                recommended=action,
                actual=action,
                outcome="verified",
            )
            for idx, (tag, action) in enumerate(perturbations)
        ]
        with tempfile.TemporaryDirectory() as tmp:
            rep_path = Path(tmp) / "rep.json"
            aar_path = Path(tmp) / "aar.md"
            rep_path.write_text(json.dumps(make_report(cases)), encoding="utf-8")
            rc = main(["--ablate", "d-term", "--aar-out", str(aar_path), str(rep_path)])
            self.assertEqual(rc, 0)
            aar_text = aar_path.read_text(encoding="utf-8")
            self.assertIn("Ablation:** d-term", aar_text)
            self.assertIn("Status:** PASS", aar_text)
            self.assertIn(
                "SPC Drift", render_aar_markdown({"status": "HOLD"}, ["OCR >3 sigma"])
            )

    def test_evidence_chain_ghost_ab_diff_and_audit_chain_verification(self) -> None:
        import hashlib

        base_case = make_case(
            "case-ab-1",
            "enc-1",
            expected="cast-meteor",
            recommended="pass",
            actual="pass",
            outcome="verified",
        )
        cand_case = make_case(
            "case-ab-1",
            "enc-1",
            expected="cast-meteor",
            recommended="cast-meteor",
            actual="cast-meteor",
            outcome="verified",
        )
        cand_case["evidenceChain"] = {
            "observationId": "obs-1",
            "factRevision": 4,
            "proposalId": "prop-1",
            "receiptId": "rcpt-1",
        }
        base_rep = make_report([base_case])
        cand_rep = make_report([cand_case])

        scored = score_report(
            cand_rep, min_labeled_cases=1, min_labeled_coverage=1.0, min_accuracy=1.0
        )
        self.assertEqual(scored["evidenceChainCompleteCases"], 1)

        ab = compare_ab_reports(base_rep, cand_rep)
        self.assertEqual(ab["matchedCases"], 1)
        self.assertEqual(ab["divergentRecommendations"], ["case-ab-1"])
        self.assertEqual(ab["improvedCases"], ["case-ab-1"])
        self.assertEqual(ab["regressedCases"], [])
        self.assertEqual(ab["accuracyDelta"], 1.0)

        with tempfile.TemporaryDirectory() as tmp:
            audit_path = Path(tmp) / "session.audit.jsonl"
            tip_path = Path(f"{audit_path}.tip")
            canonical = json.dumps(
                {
                    "data": {"slug": "minecraft"},
                    "event": "onboard.start",
                    "prev": AUDIT_CHAIN_GENESIS,
                    "seq": 1,
                    "ts": "tick_ms:100",
                },
                separators=(",", ":"),
                sort_keys=True,
            ).encode("utf-8")
            rec_hash = hashlib.sha256(canonical).hexdigest()
            record = {
                "seq": 1,
                "ts": "tick_ms:100",
                "event": "onboard.start",
                "data": {"slug": "minecraft"},
                "prev": AUDIT_CHAIN_GENESIS,
                "hash": rec_hash,
            }
            audit_path.write_text(json.dumps(record) + "\n", encoding="utf-8")
            tip_path.write_text(f"1:{rec_hash}\n", encoding="utf-8")

            verified = verify_audit_chain_jsonl(audit_path)
            self.assertTrue(verified["verified"])
            self.assertEqual(verified["recordCount"], 1)

            # Tampering with .tip fails closed
            tip_path.write_text(f"1:{'f' * 64}\n", encoding="utf-8")
            with self.assertRaises(ReportError):
                verify_audit_chain_jsonl(audit_path)


if __name__ == "__main__":
    unittest.main()
