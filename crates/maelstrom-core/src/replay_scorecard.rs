#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `replay_scorecard`: Pure-Rust `replay-scorecard-v1` offline validator and quality-gate scorer
//! (`PROP-SCORE-01`, `PROP-RUST-ECOSYSTEM-01`) with 1:1 parity against `tools/replay_scorecard.py`.
//!
//! # Invariants & Non-Authority Boundary
//! - **Offline measurement only:** Consumes a canonical `replay-scorecard-v1` JSON string and
//!   returns a typed [`ReplayScorecardResult`]. Never replays live inputs, writes files, or
//!   promotes learned outputs to authority.
//! - **Fail-closed schema rules:** Rejects duplicate case IDs, invalid outcomes, counterfactual
//!   cases marked `verified`, and `verified` outcomes missing `actualAction`.
//! - **Explicit withholding semantics:** Missing `expectedAction` = unscored; explicit
//!   `expectedAction: null` = withholding was expected; `recommendedAction: null` = system withheld.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.score.replay-report",
        inputs: &["replay-report-json", "thresholds"],
        outputs: &["gate-result", "comparison"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Canonical schema version string matching `tools/replay_scorecard.py`.
pub const REPLAY_SCORECARD_SCHEMA_VERSION: &str = "replay-scorecard-v1";

/// Quality-gate thresholds matching `tools/replay_scorecard.py` defaults.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReplayScorecardThresholds {
    /// Minimum labeled non-counterfactual cases required (`default: 20`).
    pub min_labeled_cases: usize,
    /// Minimum fraction of observed cases that must be labeled (`default: 0.5`).
    pub min_labeled_coverage: f64,
    /// Minimum recommendation match accuracy on labeled cases (`default: 0.95`).
    pub min_accuracy: f64,
}

impl Default for ReplayScorecardThresholds {
    fn default() -> Self {
        Self {
            min_labeled_cases: 20,
            min_labeled_coverage: 0.5,
            min_accuracy: 0.95,
        }
    }
}

/// Gate verdict emitted by [`score_replay_report_json`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplayGateStatus {
    /// All schema checks and quality thresholds passed.
    Pass,
    /// Schema is valid, but one or more quality thresholds were not met.
    Hold,
}

/// Complete `replay-scorecard-v1` offline scoring summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayScorecardResult {
    /// Canonical schema version (`"replay-scorecard-v1"`).
    pub schema_version: String,
    /// Final gate verdict (`Pass` or `Hold`).
    pub status: ReplayGateStatus,
    /// Optional report source label.
    pub source: String,
    /// Optional snapshot revision identifier.
    pub snapshot_revision: Option<String>,
    /// Optional pack revision identifier.
    pub pack_revision: Option<String>,
    /// `true` iff both `snapshot_revision` and `pack_revision` are non-empty.
    pub provenance_complete: bool,
    /// Thresholds applied to this evaluation.
    pub thresholds: ReplayScorecardThresholds,
    /// Total cases in report (observed + counterfactual).
    pub total_cases: usize,
    /// Non-counterfactual cases.
    pub observed_cases: usize,
    /// Counterfactual cases (never counted as observed outcomes).
    pub counterfactual_cases: usize,
    /// Observed cases with an `expectedAction` key present (including explicit `null`).
    pub scored_cases: usize,
    /// Observed cases missing `expectedAction`.
    pub unscored_cases: usize,
    /// Scored cases where `expectedAction == recommendedAction`.
    pub correct: usize,
    /// Scored cases where `expectedAction != recommendedAction`.
    pub wrong: usize,
    /// Scored cases where both `expectedAction` and `recommendedAction` were `null`.
    pub withheld_correct: usize,
    /// Scored cases where `expectedAction` was non-null but `recommendedAction` was `null`.
    pub withheld_wrong: usize,
    /// Observed cases where `override == true`.
    pub overrides: usize,
    /// Observed cases where `actualAction` was `null` / absent.
    pub actual_missing: usize,
    /// Observed cases with `outcome == "verified"`.
    pub verified_outcomes: usize,
    /// Observed cases with `outcome == "unknown"`.
    pub unknown_outcomes: usize,
    /// Observed cases with `outcome == "failed"`.
    pub failed_outcomes: usize,
    /// Observed cases with `outcome == "n/a"`.
    pub na_outcomes: usize,
    /// Observed cases with a complete `evidenceChain` object.
    pub evidence_complete_cases: usize,
    /// `scored_cases / observed_cases` (`0.0` if no observed cases).
    pub labeled_coverage: f64,
    /// `correct / scored_cases` (`None` if no scored cases).
    pub accuracy: Option<f64>,
    /// `verified_outcomes / observed_cases` (`0.0` if no observed cases).
    pub verified_outcome_coverage: f64,
    /// Distinct encounter IDs across observed cases.
    pub distinct_encounters: usize,
    /// Human-readable hold reasons (empty iff `status == ReplayGateStatus::Pass`).
    pub reasons: Vec<String>,
}

fn require_non_empty_str(val: Option<&Value>, field: &str) -> Result<String, String> {
    let Some(s) = val.and_then(Value::as_str) else {
        return Err(format!("{field} must be a non-empty string"));
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} must be a non-empty string"));
    }
    Ok(trimmed.to_string())
}

fn optional_action(val: Option<&Value>, field: &str) -> Result<Option<String>, String> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(other) => Ok(Some(require_non_empty_str(Some(other), field)?)),
    }
}

/// Parses, validates, and scores a `replay-scorecard-v1` JSON report against `thresholds`.
pub fn score_replay_report_json(
    report_json: &str,
    thresholds: ReplayScorecardThresholds,
) -> Result<ReplayScorecardResult, String> {
    if !(0.0..=1.0).contains(&thresholds.min_labeled_coverage)
        || !thresholds.min_labeled_coverage.is_finite()
    {
        return Err("min_labeled_coverage must be between 0 and 1".to_string());
    }
    if !(0.0..=1.0).contains(&thresholds.min_accuracy) || !thresholds.min_accuracy.is_finite() {
        return Err("min_accuracy must be between 0 and 1".to_string());
    }

    let root: Value =
        serde_json::from_str(report_json).map_err(|e| format!("invalid JSON: {e}"))?;
    let obj = root
        .as_object()
        .ok_or_else(|| "report must be a JSON object".to_string())?;
    let schema = obj
        .get("schemaVersion")
        .and_then(Value::as_str)
        .unwrap_or("");
    if schema != REPLAY_SCORECARD_SCHEMA_VERSION {
        return Err(format!(
            "schemaVersion must be '{REPLAY_SCORECARD_SCHEMA_VERSION}'"
        ));
    }

    let source = match obj.get("source") {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        _ => return Err("source must be a string".to_string()),
    };
    let snapshot_revision = match obj.get("snapshotRevision") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        _ => return Err("snapshotRevision must be a string or null".to_string()),
    };
    let pack_revision = match obj.get("packRevision") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        _ => return Err("packRevision must be a string or null".to_string()),
    };

    let raw_cases = obj
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| "cases must be a JSON array".to_string())?;
    if raw_cases.is_empty() {
        return Err("cases must not be empty".to_string());
    }

    let mut seen_ids = BTreeSet::new();
    let mut distinct_encounters = BTreeSet::new();
    let mut observed_cases = 0usize;
    let mut counterfactual_cases = 0usize;
    let mut scored_cases = 0usize;
    let mut unscored_cases = 0usize;
    let mut correct = 0usize;
    let mut withheld_correct = 0usize;
    let mut withheld_wrong = 0usize;
    let mut overrides = 0usize;
    let mut actual_missing = 0usize;
    let mut verified_outcomes = 0usize;
    let mut unknown_outcomes = 0usize;
    let mut failed_outcomes = 0usize;
    let mut na_outcomes = 0usize;
    let mut evidence_complete_cases = 0usize;

    for (idx, raw) in raw_cases.iter().enumerate() {
        let case_obj = raw
            .as_object()
            .ok_or_else(|| format!("cases[{idx}] must be an object"))?;
        let case_id = require_non_empty_str(case_obj.get("id"), &format!("cases[{idx}].id"))?;
        if !seen_ids.insert(case_id.clone()) {
            return Err(format!("duplicate case id: {case_id}"));
        }
        let encounter_id = require_non_empty_str(
            case_obj.get("encounterId"),
            &format!("cases[{idx}].encounterId"),
        )?;

        let expected_key_present = case_obj.contains_key("expectedAction");
        let expected = if expected_key_present {
            optional_action(
                case_obj.get("expectedAction"),
                &format!("cases[{idx}].expectedAction"),
            )?
        } else {
            None
        };
        let recommended = optional_action(
            case_obj.get("recommendedAction"),
            &format!("cases[{idx}].recommendedAction"),
        )?;
        let actual = optional_action(
            case_obj.get("actualAction"),
            &format!("cases[{idx}].actualAction"),
        )?;

        let override_flag = match case_obj.get("override") {
            None => false,
            Some(Value::Bool(b)) => *b,
            _ => return Err(format!("cases[{idx}].override must be a boolean")),
        };
        let counterfactual = match case_obj.get("counterfactual") {
            None => false,
            Some(Value::Bool(b)) => *b,
            _ => return Err(format!("cases[{idx}].counterfactual must be a boolean")),
        };
        let outcome = match case_obj.get("outcome") {
            None => "unknown",
            Some(Value::String(s))
                if matches!(s.as_str(), "verified" | "unknown" | "failed" | "n/a") =>
            {
                s.as_str()
            }
            _ => {
                return Err(format!(
                    "cases[{idx}].outcome must be one of verified, unknown, failed, n/a"
                ));
            }
        };

        if counterfactual && outcome == "verified" {
            return Err(format!(
                "cases[{idx}]: counterfactual outcome cannot be verified"
            ));
        }
        if !counterfactual && actual.is_none() && outcome == "verified" {
            return Err(format!(
                "cases[{idx}]: verified outcome requires actualAction"
            ));
        }

        let mut ev_complete = false;
        if let Some(ev_val) = case_obj.get("evidenceChain") {
            if !ev_val.is_null() {
                let ev_obj = ev_val
                    .as_object()
                    .ok_or_else(|| format!("cases[{idx}].evidenceChain must be an object"))?;
                let _ = require_non_empty_str(
                    ev_obj.get("observationId"),
                    &format!("cases[{idx}].evidenceChain.observationId"),
                )?;
                let _ = require_non_empty_str(
                    ev_obj.get("proposalId"),
                    &format!("cases[{idx}].evidenceChain.proposalId"),
                )?;
                ev_complete = true;
            }
        }

        if counterfactual {
            counterfactual_cases += 1;
            continue;
        }

        observed_cases += 1;
        distinct_encounters.insert(encounter_id);
        if override_flag {
            overrides += 1;
        }
        if actual.is_none() {
            actual_missing += 1;
        }
        if ev_complete {
            evidence_complete_cases += 1;
        }
        match outcome {
            "verified" => verified_outcomes += 1,
            "unknown" => unknown_outcomes += 1,
            "failed" => failed_outcomes += 1,
            _ => na_outcomes += 1,
        }

        if expected_key_present {
            scored_cases += 1;
            if expected == recommended {
                correct += 1;
            }
            if expected.is_none() && recommended.is_none() {
                withheld_correct += 1;
            }
            if expected.is_some() && recommended.is_none() {
                withheld_wrong += 1;
            }
        } else {
            unscored_cases += 1;
        }
    }

    let wrong = scored_cases.saturating_sub(correct);
    let labeled_coverage = if observed_cases == 0 {
        0.0
    } else {
        scored_cases as f64 / observed_cases as f64
    };
    let accuracy = if scored_cases == 0 {
        None
    } else {
        Some(correct as f64 / scored_cases as f64)
    };
    let verified_outcome_coverage = if observed_cases == 0 {
        0.0
    } else {
        verified_outcomes as f64 / observed_cases as f64
    };

    let mut reasons = Vec::new();
    if observed_cases == 0 {
        reasons.push("no observed non-counterfactual cases".to_string());
    }
    if scored_cases == 0 {
        reasons.push("no labeled non-counterfactual cases".to_string());
    }
    if scored_cases < thresholds.min_labeled_cases {
        reasons.push(format!(
            "labeled cases {scored_cases} below minimum {}",
            thresholds.min_labeled_cases
        ));
    }
    if labeled_coverage < thresholds.min_labeled_coverage {
        reasons.push(format!(
            "labeled coverage {labeled_coverage:.6} below minimum {:.6}",
            thresholds.min_labeled_coverage
        ));
    }
    if accuracy.map_or(true, |acc| acc < thresholds.min_accuracy) {
        let acc_str = accuracy.map_or_else(|| "none".to_string(), |a| format!("{a:.6}"));
        reasons.push(format!(
            "labeled accuracy {acc_str} below minimum {:.6}",
            thresholds.min_accuracy
        ));
    }

    let status = if reasons.is_empty() {
        ReplayGateStatus::Pass
    } else {
        ReplayGateStatus::Hold
    };
    let provenance_complete = snapshot_revision.as_deref().is_some_and(|s| !s.is_empty())
        && pack_revision.as_deref().is_some_and(|s| !s.is_empty());

    Ok(ReplayScorecardResult {
        schema_version: REPLAY_SCORECARD_SCHEMA_VERSION.to_string(),
        status,
        source,
        snapshot_revision,
        pack_revision,
        provenance_complete,
        thresholds,
        total_cases: raw_cases.len(),
        observed_cases,
        counterfactual_cases,
        scored_cases,
        unscored_cases,
        correct,
        wrong,
        withheld_correct,
        withheld_wrong,
        overrides,
        actual_missing,
        verified_outcomes,
        unknown_outcomes,
        failed_outcomes,
        na_outcomes,
        evidence_complete_cases,
        labeled_coverage,
        accuracy,
        verified_outcome_coverage,
        distinct_encounters: distinct_encounters.len(),
        reasons,
    })
}

/// Baseline vs candidate A/B scorecard comparison summary (`PROP-SCORE-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayScorecardComparison {
    /// Baseline gate status (`Pass` or `Hold`).
    pub baseline_status: ReplayGateStatus,
    /// Candidate gate status (`Pass` or `Hold`).
    pub candidate_status: ReplayGateStatus,
    /// `candidate.accuracy - baseline.accuracy` (or `0.0` if either is `None`).
    pub accuracy_delta: f64,
    /// `candidate.labeled_coverage - baseline.labeled_coverage`.
    pub labeled_coverage_delta: f64,
    /// `candidate.verified_outcome_coverage - baseline.verified_outcome_coverage`.
    pub verified_outcome_coverage_delta: f64,
    /// `true` if candidate regressed accuracy (`< -1e-6`), held when baseline passed, or gained wrong cases.
    pub regressed: bool,
    /// Human-readable comparison summary.
    pub summary: String,
}

/// Compares a candidate [`ReplayScorecardResult`] against a baseline [`ReplayScorecardResult`].
#[must_use]
pub fn compare_scorecard_reports(
    baseline: &ReplayScorecardResult,
    candidate: &ReplayScorecardResult,
) -> ReplayScorecardComparison {
    let base_acc = baseline.accuracy.unwrap_or(0.0);
    let cand_acc = candidate.accuracy.unwrap_or(0.0);
    let accuracy_delta = cand_acc - base_acc;
    let labeled_coverage_delta = candidate.labeled_coverage - baseline.labeled_coverage;
    let verified_outcome_coverage_delta =
        candidate.verified_outcome_coverage - baseline.verified_outcome_coverage;
    let regressed = (baseline.status == ReplayGateStatus::Pass
        && candidate.status == ReplayGateStatus::Hold)
        || accuracy_delta < -1e-6
        || candidate.wrong > baseline.wrong;
    let summary = format!(
        "baseline={:?} candidate={:?} acc_delta={:+.4} cov_delta={:+.4} regressed={}",
        baseline.status, candidate.status, accuracy_delta, labeled_coverage_delta, regressed
    );
    ReplayScorecardComparison {
        baseline_status: baseline.status,
        candidate_status: candidate.status,
        accuracy_delta,
        labeled_coverage_delta,
        verified_outcome_coverage_delta,
        regressed,
        summary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASELINE_FIXTURE: &str =
        include_str!("../../../tools/fixtures/replay_scorecard_baseline.json");

    #[test]
    fn rust_replay_scorecard_matches_python_ci_baseline_fixture_exactly() {
        let res = score_replay_report_json(BASELINE_FIXTURE, ReplayScorecardThresholds::default())
            .expect("baseline fixture must parse");
        assert_eq!(res.status, ReplayGateStatus::Pass);
        assert!(res.provenance_complete);
        assert_eq!(res.total_cases, 21);
        assert_eq!(res.observed_cases, 21);
        assert_eq!(res.counterfactual_cases, 0);
        assert_eq!(res.scored_cases, 20);
        assert_eq!(res.unscored_cases, 1);
        assert_eq!(res.correct, 20);
        assert_eq!(res.wrong, 0);
        assert_eq!(res.withheld_correct, 10);
        assert_eq!(res.withheld_wrong, 0);
        assert_eq!(res.verified_outcomes, 10);
        assert_eq!(res.na_outcomes, 10);
        assert_eq!(res.unknown_outcomes, 1);
        assert_eq!(res.accuracy, Some(1.0));
        assert!(res.reasons.is_empty());
    }

    #[test]
    fn rust_replay_scorecard_rejects_counterfactual_verified_and_duplicate_ids() {
        let bad_cf = r#"{"schemaVersion":"replay-scorecard-v1","cases":[{"id":"c1","encounterId":"e1","actualAction":"a","outcome":"verified","counterfactual":true}]}"#;
        assert!(score_replay_report_json(bad_cf, ReplayScorecardThresholds::default()).is_err());

        let dup = r#"{"schemaVersion":"replay-scorecard-v1","cases":[{"id":"c1","encounterId":"e1","outcome":"unknown"},{"id":"c1","encounterId":"e2","outcome":"unknown"}]}"#;
        assert!(score_replay_report_json(dup, ReplayScorecardThresholds::default()).is_err());
    }

    #[test]
    fn compare_scorecard_reports_detects_no_regression_on_identical_baseline() {
        let base = score_replay_report_json(BASELINE_FIXTURE, ReplayScorecardThresholds::default())
            .expect("baseline");
        let cmp = compare_scorecard_reports(&base, &base);
        assert!(!cmp.regressed);
        assert!((cmp.accuracy_delta).abs() < 1e-9);
        assert_eq!(cmp.baseline_status, ReplayGateStatus::Pass);
        assert_eq!(cmp.candidate_status, ReplayGateStatus::Pass);
    }
}
