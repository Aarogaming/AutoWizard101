#!/usr/bin/env python
"""Offline replay scorecard validator.

Consumes a canonical ``replay-scorecard-v1`` JSON report and emits a JSON
quality-gate result on stdout. The validator never replays decisions, generates
actions, writes reports, or contacts a live game.

Case semantics:

* Missing ``expectedAction`` means the case is unscored.
* Explicit ``expectedAction: null`` means withholding was the correct action.
* ``recommendedAction: null`` means the system withheld.
* Counterfactual cases are counted separately and never treated as observed
  actions or verified outcomes.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
from pathlib import Path
from typing import Any

SCHEMA_VERSION = "replay-scorecard-v1"
VALID_OUTCOMES = {"verified", "unknown", "failed", "n/a"}
AUDIT_CHAIN_GENESIS = "0" * 64


class ReportError(ValueError):
    """Raised when a report or case does not satisfy the schema."""


def _require_non_empty_string(value: Any, field: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise ReportError(f"{field} must be a non-empty string")
    return value.strip()


def _optional_action(value: Any, field: str) -> str | None:
    if value is None:
        return None
    return _require_non_empty_string(value, field)


def _optional_revision(value: Any, field: str) -> str | None:
    if value is None:
        return None
    if not isinstance(value, str):
        raise ReportError(f"{field} must be a string or null")
    return value


def load_report(path: Path) -> Any:
    """Load a UTF-8 JSON report from ``path``."""
    if not path.is_file():
        raise ReportError(f"report file not found: {path}")
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except UnicodeDecodeError as error:
        raise ReportError(f"report is not UTF-8: {error}") from error
    except json.JSONDecodeError as error:
        raise ReportError(f"invalid JSON: {error}") from error


def _normalise_case(raw: Any, index: int, seen_ids: set[str]) -> dict[str, Any]:
    if not isinstance(raw, dict):
        raise ReportError(f"cases[{index}] must be an object")

    case_id = _require_non_empty_string(raw.get("id"), f"cases[{index}].id")
    if case_id in seen_ids:
        raise ReportError(f"duplicate case id: {case_id}")
    seen_ids.add(case_id)

    encounter_id = _require_non_empty_string(
        raw.get("encounterId"), f"cases[{index}].encounterId"
    )

    expected_key_present = "expectedAction" in raw
    expected = (
        _optional_action(raw["expectedAction"], f"cases[{index}].expectedAction")
        if expected_key_present
        else None
    )
    recommended = _optional_action(
        raw.get("recommendedAction"), f"cases[{index}].recommendedAction"
    )
    actual = _optional_action(raw.get("actualAction"), f"cases[{index}].actualAction")

    override = raw.get("override", False)
    if not isinstance(override, bool):
        raise ReportError(f"cases[{index}].override must be a boolean")

    counterfactual = raw.get("counterfactual", False)
    if not isinstance(counterfactual, bool):
        raise ReportError(f"cases[{index}].counterfactual must be a boolean")

    outcome = raw.get("outcome", "unknown")
    if not isinstance(outcome, str) or outcome not in VALID_OUTCOMES:
        raise ReportError(
            f"cases[{index}].outcome must be one of {sorted(VALID_OUTCOMES)}"
        )

    if counterfactual and outcome == "verified":
        raise ReportError(f"cases[{index}]: counterfactual outcome cannot be verified")
    if not counterfactual and actual is None and outcome == "verified":
        raise ReportError(f"cases[{index}]: verified outcome requires actualAction")

    evidence_complete = False
    if "evidenceChain" in raw and raw["evidenceChain"] is not None:
        ev = raw["evidenceChain"]
        if not isinstance(ev, dict):
            raise ReportError(f"cases[{index}].evidenceChain must be an object")
        _require_non_empty_string(
            ev.get("observationId"), f"cases[{index}].evidenceChain.observationId"
        )
        _require_non_empty_string(
            ev.get("proposalId"), f"cases[{index}].evidenceChain.proposalId"
        )
        _require_non_empty_string(
            ev.get("receiptId"), f"cases[{index}].evidenceChain.receiptId"
        )
        fact_rev = ev.get("factRevision")
        if not isinstance(fact_rev, int) or isinstance(fact_rev, bool) or fact_rev < 0:
            raise ReportError(
                f"cases[{index}].evidenceChain.factRevision must be a non-negative integer"
            )
        evidence_complete = True

    return {
        "id": case_id,
        "encounterId": encounter_id,
        "expectedKeyPresent": expected_key_present,
        "expectedAction": expected,
        "recommendedAction": recommended,
        "actualAction": actual,
        "override": override,
        "outcome": outcome,
        "counterfactual": counterfactual,
        "evidenceChainComplete": evidence_complete,
    }


def _validate_thresholds(
    min_labeled_cases: int, min_labeled_coverage: float, min_accuracy: float
) -> None:
    if min_labeled_cases < 0:
        raise ReportError("min_labeled_cases must be non-negative")
    if not 0.0 <= min_labeled_coverage <= 1.0:
        raise ReportError("min_labeled_coverage must be between 0 and 1")
    if not 0.0 <= min_accuracy <= 1.0:
        raise ReportError("min_accuracy must be between 0 and 1")


def score_report(
    report: Any,
    *,
    min_labeled_cases: int = 20,
    min_labeled_coverage: float = 0.5,
    min_accuracy: float = 0.95,
) -> dict[str, Any]:
    """Validate and score a loaded replay report.

    Returns a JSON-serialisable result. Raises :class:`ReportError` for schema
    violations; callers decide how to represent ``INVALID`` output.
    """
    _validate_thresholds(min_labeled_cases, min_labeled_coverage, min_accuracy)

    if not isinstance(report, dict):
        raise ReportError("report must be a JSON object")
    if report.get("schemaVersion") != SCHEMA_VERSION:
        raise ReportError(f"schemaVersion must be {SCHEMA_VERSION!r}")

    source = report.get("source", "")
    if not isinstance(source, str):
        raise ReportError("source must be a string")
    snapshot_revision = _optional_revision(
        report.get("snapshotRevision"), "snapshotRevision"
    )
    pack_revision = _optional_revision(report.get("packRevision"), "packRevision")

    raw_cases = report.get("cases")
    if not isinstance(raw_cases, list):
        raise ReportError("cases must be a JSON array")
    if not raw_cases:
        raise ReportError("cases must not be empty")

    seen_ids: set[str] = set()
    cases = [
        _normalise_case(raw, index, seen_ids) for index, raw in enumerate(raw_cases)
    ]
    observed = [case for case in cases if not case["counterfactual"]]
    counterfactuals = [case for case in cases if case["counterfactual"]]
    scored = [case for case in observed if case["expectedKeyPresent"]]
    unscored = [case for case in observed if not case["expectedKeyPresent"]]

    correct = sum(
        case["expectedAction"] == case["recommendedAction"] for case in scored
    )
    wrong = len(scored) - correct
    withheld_correct = sum(
        case["expectedAction"] is None and case["recommendedAction"] is None
        for case in scored
    )
    withheld_wrong = sum(
        case["expectedAction"] is not None and case["recommendedAction"] is None
        for case in scored
    )
    overrides = sum(case["override"] for case in observed)
    actual_missing = sum(case["actualAction"] is None for case in observed)

    verified_outcomes = sum(case["outcome"] == "verified" for case in observed)
    unknown_outcomes = sum(case["outcome"] == "unknown" for case in observed)
    failed_outcomes = sum(case["outcome"] == "failed" for case in observed)
    na_outcomes = sum(case["outcome"] == "n/a" for case in observed)
    evidence_complete_cases = sum(case["evidenceChainComplete"] for case in observed)

    labeled_coverage = len(scored) / len(observed) if observed else 0.0
    accuracy = correct / len(scored) if scored else None
    verified_outcome_coverage = verified_outcomes / len(observed) if observed else 0.0
    distinct_encounters = sorted({case["encounterId"] for case in observed})

    reasons: list[str] = []
    if not observed:
        reasons.append("no observed non-counterfactual cases")
    if not scored:
        reasons.append("no labeled non-counterfactual cases")
    if len(scored) < min_labeled_cases:
        reasons.append(f"labeled cases {len(scored)} below minimum {min_labeled_cases}")
    if labeled_coverage < min_labeled_coverage:
        reasons.append(
            "labeled coverage "
            f"{labeled_coverage:.6f} below minimum {min_labeled_coverage:.6f}"
        )
    if accuracy is None or accuracy < min_accuracy:
        reasons.append(
            "labeled accuracy "
            f"{'none' if accuracy is None else format(accuracy, '.6f')} "
            f"below minimum {min_accuracy:.6f}"
        )

    return {
        "schemaVersion": SCHEMA_VERSION,
        "status": "HOLD" if reasons else "PASS",
        "source": source,
        "snapshotRevision": snapshot_revision,
        "packRevision": pack_revision,
        "provenanceComplete": bool(snapshot_revision and pack_revision),
        "thresholds": {
            "minLabeledCases": min_labeled_cases,
            "minLabeledCoverage": min_labeled_coverage,
            "minAccuracy": min_accuracy,
        },
        "totalCases": len(cases),
        "observedCases": len(observed),
        "counterfactualCases": len(counterfactuals),
        "scoredCases": len(scored),
        "unscoredCases": len(unscored),
        "labeledCoverage": labeled_coverage,
        "distinctEncounters": distinct_encounters,
        "distinctEncounterCount": len(distinct_encounters),
        "correct": correct,
        "wrong": wrong,
        "withheldCorrect": withheld_correct,
        "withheldWrong": withheld_wrong,
        "overrides": overrides,
        "actualActionMissing": actual_missing,
        "verifiedOutcomes": verified_outcomes,
        "unknownOutcomes": unknown_outcomes,
        "failedOutcomes": failed_outcomes,
        "naOutcomes": na_outcomes,
        "evidenceChainCompleteCases": evidence_complete_cases,
        "verifiedOutcomeCoverage": verified_outcome_coverage,
        "accuracyOnLabeledCases": accuracy,
        "reasons": reasons,
        "scope": (
            "Saved report schema validation only; not a replay execution, "
            "live observation, learned-policy promotion, or gameplay outcome."
        ),
    }


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.ArgumentDefaultsHelpFormatter
    )
    parser.add_argument("report", help="path to a replay-scorecard-v1 JSON report")
    parser.add_argument(
        "--min-labeled-cases", type=int, default=20, help="minimum labeled cases"
    )
    parser.add_argument(
        "--min-labeled-coverage",
        type=float,
        default=0.5,
        help="minimum labeled coverage from 0 to 1",
    )
    parser.add_argument(
        "--min-accuracy",
        type=float,
        default=0.95,
        help="minimum accuracy on labeled cases from 0 to 1",
    )
    parser.add_argument(
        "--ablate",
        default=None,
        help="optional feature name to ablate (excludes cases tagged ablatedBy==feature)",
    )
    parser.add_argument(
        "--aar-out",
        default=None,
        help="optional path to write a markdown After-Action Review (AAR) summary",
    )
    parser.add_argument(
        "--compare-baseline",
        default=None,
        help="optional baseline replay-scorecard-v1 JSON path for Ghost Racing A/B diff",
    )
    parser.add_argument(
        "--audit-chain",
        default=None,
        help="optional hash-chained .audit.jsonl path to cryptographically verify",
    )
    return parser


def compare_ab_reports(
    baseline_report: dict[str, Any], candidate_report: dict[str, Any]
) -> dict[str, Any]:
    """Computes Differential 'Ghost Racing' A/B diffs between baseline and candidate reports."""
    base_res = score_report(
        baseline_report, min_labeled_cases=0, min_labeled_coverage=0.0, min_accuracy=0.0
    )
    cand_res = score_report(
        candidate_report,
        min_labeled_cases=0,
        min_labeled_coverage=0.0,
        min_accuracy=0.0,
    )
    base_cases = {
        c["id"]: c
        for c in baseline_report.get("cases", [])
        if isinstance(c, dict) and not c.get("counterfactual", False)
    }
    cand_cases = {
        c["id"]: c
        for c in candidate_report.get("cases", [])
        if isinstance(c, dict) and not c.get("counterfactual", False)
    }
    shared_ids = sorted(set(base_cases).intersection(cand_cases))
    divergent: list[str] = []
    improved: list[str] = []
    regressed: list[str] = []
    for cid in shared_ids:
        b = base_cases[cid]
        c = cand_cases[cid]
        b_rec = b.get("recommendedAction")
        c_rec = c.get("recommendedAction")
        if b_rec != c_rec:
            divergent.append(cid)
        if "expectedAction" in b and "expectedAction" in c:
            b_ok = b_rec == b.get("expectedAction")
            c_ok = c_rec == c.get("expectedAction")
            if not b_ok and c_ok:
                improved.append(cid)
            elif b_ok and not c_ok:
                regressed.append(cid)
    b_acc = base_res.get("accuracyOnLabeledCases")
    c_acc = cand_res.get("accuracyOnLabeledCases")
    acc_delta = (
        round(c_acc - b_acc, 6)
        if isinstance(b_acc, float) and isinstance(c_acc, float)
        else None
    )
    return {
        "matchedCases": len(shared_ids),
        "divergentRecommendations": divergent,
        "improvedCases": improved,
        "regressedCases": regressed,
        "accuracyDelta": acc_delta,
    }


def verify_audit_chain_jsonl(log_path: Path) -> dict[str, Any]:
    """Verifies a SHA-256 hash-chained .audit.jsonl log matching Rust's audit_chain.rs."""
    if not log_path.is_file():
        raise ReportError(f"audit chain file not found: {log_path}")
    raw_bytes = log_path.read_bytes()
    if raw_bytes and not raw_bytes.endswith(b"\n"):
        raise ReportError("truncated audit JSONL line (missing trailing newline)")
    text = raw_bytes.decode("utf-8")
    expected_seq = 1
    expected_prev = AUDIT_CHAIN_GENESIS
    for line_no, raw_line in enumerate(text.splitlines(), start=1):
        if not raw_line.strip():
            raise ReportError(f"blank line inside audit log at line {line_no}")
        rec = json.loads(raw_line)
        if rec.get("seq") != expected_seq:
            raise ReportError(
                f"audit sequence mismatch at line {line_no}: expected {expected_seq}, got {rec.get('seq')}"
            )
        if rec.get("prev") != expected_prev:
            raise ReportError(f"broken audit prev link at line {line_no}")
        canonical = json.dumps(
            {
                "data": rec.get("data"),
                "event": rec.get("event"),
                "prev": rec.get("prev"),
                "seq": rec.get("seq"),
                "ts": rec.get("ts"),
            },
            separators=(",", ":"),
            sort_keys=True,
            ensure_ascii=False,
        ).encode("utf-8")
        computed = hashlib.sha256(canonical).hexdigest()
        if rec.get("hash") != computed:
            raise ReportError(f"audit hash mismatch at line {line_no}")
        expected_prev = computed
        expected_seq += 1

    record_count = expected_seq - 1
    tip_path = Path(f"{log_path}.tip")
    if tip_path.is_file():
        expected_anchor = f"{record_count}:{expected_prev}"
        actual_anchor = tip_path.read_text(encoding="utf-8").strip()
        if actual_anchor != expected_anchor:
            raise ReportError(
                f"audit tip anchor mismatch: expected {expected_anchor}, got {actual_anchor}"
            )
    return {
        "verified": True,
        "recordCount": record_count,
        "tipHash": expected_prev,
    }


def check_spc_drift(
    baseline: list[float], observed: list[float], sigma: float = 3.0
) -> dict[str, Any]:
    """Detects >N-sigma Statistical Process Control (SPC) drift between baseline and observed samples."""
    if not baseline or not observed:
        return {"drift": False, "zScore": 0.0, "baselineMean": 0.0, "observedMean": 0.0}
    b_mean = sum(baseline) / len(baseline)
    variance = sum((x - b_mean) ** 2 for x in baseline) / max(1, len(baseline))
    std = math.sqrt(variance) if variance > 1e-12 else 1e-6
    o_mean = sum(observed) / len(observed)
    z = abs(o_mean - b_mean) / std
    return {
        "drift": z > sigma,
        "zScore": round(z, 3),
        "baselineMean": round(b_mean, 4),
        "observedMean": round(o_mean, 4),
    }


def render_aar_markdown(
    result: dict[str, Any], spc_warnings: list[str] | None = None
) -> str:
    """Renders a concise markdown After-Action Review (AAR) from a scorecard result."""
    lines = [
        "# Maelstrom Replay After-Action Review (AAR)",
        f"- **Status:** {result.get('status')}",
        f"- **Accuracy (labeled):** {result.get('accuracyOnLabeledCases')}",
        f"- **Labeled coverage:** {result.get('labeledCoverage')}",
        f"- **Ablation:** {result.get('ablationFeature') or 'none'}",
        f"- **Reasons:** {', '.join(result.get('reasons') or []) or 'none'}",
    ]
    if spc_warnings:
        lines.append("## SPC Drift Warnings")
        lines.extend(f"- {w}" for w in spc_warnings)
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        report = load_report(Path(args.report))
        if (
            args.ablate
            and isinstance(report, dict)
            and isinstance(report.get("cases"), list)
        ):
            report = dict(report)
            report["cases"] = [
                c
                for c in report["cases"]
                if not isinstance(c, dict) or c.get("ablatedBy") != args.ablate
            ]
        result = score_report(
            report,
            min_labeled_cases=args.min_labeled_cases,
            min_labeled_coverage=args.min_labeled_coverage,
            min_accuracy=args.min_accuracy,
        )
        if args.ablate:
            result["ablationFeature"] = args.ablate
        if args.compare_baseline:
            base_report = load_report(Path(args.compare_baseline))
            result["abComparison"] = compare_ab_reports(base_report, report)
        if args.audit_chain:
            result["auditChain"] = verify_audit_chain_jsonl(Path(args.audit_chain))
        if args.aar_out:
            Path(args.aar_out).write_text(render_aar_markdown(result), encoding="utf-8")
    except ReportError as error:
        result = {
            "schemaVersion": SCHEMA_VERSION,
            "status": "INVALID",
            "errors": [str(error)],
            "scope": "Saved report schema validation only; no score was produced.",
        }
        print(json.dumps(result, indent=2, ensure_ascii=False, sort_keys=True))
        return 2

    print(json.dumps(result, indent=2, ensure_ascii=False, sort_keys=True))
    return 0 if result["status"] == "PASS" else 1


if __name__ == "__main__":
    raise SystemExit(main())
