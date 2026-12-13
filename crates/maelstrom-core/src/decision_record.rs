//! `decision_record`: Pure, versioned decision-record schema and soft-coded feature scorer.
//!
//! Separates hard **Eligibility** (safety, ownership, prerequisites) from soft **Ranking Weights**,
//! records explicit `Unknown` feature values, preserves `Predicted` vs. `ObservedVerified` outcome
//! labels, and supports deterministic offline counterfactual replay across weight candidates.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.decision.feature-score",
        inputs: &["candidate-features", "weights"],
        outputs: &["eligible-ranking", "decision-record"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Explicit known/unknown scalar feature inside a decision tensor row.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum FeatureValue {
    Known(f64),
    Unknown,
}

/// One row in a decision's named feature tensor (one legal action + target pair).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateActionFeatures {
    pub action_id: String,
    pub target_id: Option<String>,
    pub eligible: bool,
    #[serde(default)]
    pub ineligibility_reason: Option<String>,
    pub features: BTreeMap<String, FeatureValue>,
    pub predicted_score: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeLabel {
    Predicted,
    ObservedVerified,
    ObservedUncertain,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionOutcomeRecord {
    pub action_id: String,
    pub label: OutcomeLabel,
    pub succeeded: Option<bool>,
    pub summary: String,
}

/// Typed provenance chain linking observation -> fact revision -> proposal -> receipt ->
/// outcome (`PROP-SCORE-01` Evidence DAG) so runtime 5W1H+BDA traces stay machine-queryable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceChain {
    pub observation_id: String,
    pub fact_revision: u64,
    pub proposal_id: String,
    pub receipt_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<String>,
}

impl EvidenceChain {
    /// True when the causal chain names non-empty observation, proposal, and receipt IDs on a
    /// non-zero fact revision.
    pub fn is_complete(&self) -> bool {
        self.fact_revision > 0
            && !self.observation_id.trim().is_empty()
            && !self.proposal_id.trim().is_empty()
            && !self.receipt_id.trim().is_empty()
    }
}

/// Immutable, versioned record linking one borrowed snapshot/pack revision to the eligible
/// alternatives, named feature tensor, applied weights, recommendation, actual action/override,
/// and verified outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRecord {
    pub schema_version: u32,
    pub decision_id: String,
    pub game_id: String,
    pub snapshot_revision: u64,
    pub pack_revision: String,
    pub candidates: Vec<CandidateActionFeatures>,
    pub weights: BTreeMap<String, f64>,
    pub recommended_action_id: Option<String>,
    pub actual_action_id: Option<String>,
    pub was_user_override: bool,
    pub outcome: Option<DecisionOutcomeRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_chain: Option<EvidenceChain>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CounterfactualReplayDiff {
    pub decision_id: String,
    pub original_recommendation: Option<String>,
    pub replayed_recommendation: Option<String>,
    pub changed: bool,
    pub unknown_feature_count: usize,
}

impl DecisionRecord {
    pub const SCHEMA_VERSION: u32 = 1;

    /// Deterministically ranks all `eligible == true` candidates using `weights`.
    /// Ineligible candidates are never selected regardless of feature weights.
    /// `FeatureValue::Unknown` contributes `0.0` while remaining explicitly countable.
    pub fn rank_eligible_candidates(
        candidates: &[CandidateActionFeatures],
        weights: &BTreeMap<String, f64>,
    ) -> Vec<(String, f64, usize)> {
        let mut scored: Vec<(String, f64, usize)> = candidates
            .iter()
            .filter(|c| c.eligible)
            .map(|c| {
                let mut score = 0.0_f64;
                let mut unknowns = 0usize;
                for (name, val) in &c.features {
                    match val {
                        FeatureValue::Known(v) if v.is_finite() => {
                            if let Some(&w) = weights.get(name) {
                                if w.is_finite() {
                                    score += v * w;
                                }
                            }
                        }
                        _ => unknowns += 1,
                    }
                }
                (c.action_id.clone(), score, unknowns)
            })
            .collect();

        scored.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(core::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        scored
    }

    /// Replays this recorded decision under `candidate_weights` without mutating the record,
    /// reporting whether the top recommendation flipped.
    pub fn replay_with_weights(
        &self,
        candidate_weights: &BTreeMap<String, f64>,
    ) -> CounterfactualReplayDiff {
        let ranked = Self::rank_eligible_candidates(&self.candidates, candidate_weights);
        let replayed_rec = ranked.first().map(|(id, _, _)| id.clone());
        let unknowns = ranked.first().map(|(_, _, u)| *u).unwrap_or(0);
        let changed = replayed_rec != self.recommended_action_id;
        CounterfactualReplayDiff {
            decision_id: self.decision_id.clone(),
            original_recommendation: self.recommended_action_id.clone(),
            replayed_recommendation: replayed_rec,
            changed,
            unknown_feature_count: unknowns,
        }
    }
}
