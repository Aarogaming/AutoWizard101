#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `multiview_agreement`: MIT `UQ-DAAAM`-inspired multi-view uncertainty gate (`Unknown` as a
//! first-class state) paired with MIT `HardFlow`-inspired final-action hard constraint projection
//! (`PROP-UI-STATE-01`, `PROP-WATCHDOG-01`, `PROP-ORGANELLE-01`).
//!
//! # GlassBox Guarantees
//! 1. **Multi-View Agreement (`evaluate_multiview_agreement`):** High-stakes facts promote to
//!    `Confirmed` *only* when at least `min_distinct_views` independent sensor modalities agree on
//!    the exact same label. Disagreement or single-view isolation yields explicit `Unknown` — never
//!    trusting raw model confidence.
//! 2. **HardFlow Action Projection (`project_proposal_to_admissible_action`):** Untrusted
//!    models/utilities may propose freely, but the final dispatch boundary enforces
//!    `FLOOR_DENIED_ACTIONS` + `PermissionPolicy` + admissible-set projection:
//!    - Banned/denied actions are **always `Withheld`** (never projected).
//!    - Out-of-set non-banned actions project deterministically to an explicit permitted
//!      `safe_fallback` (e.g., `"hold"` / `"pass"`) or `Withheld` with an auditable reason.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.sensing.multiview-agreement",
        inputs: &["sensor-views", "proposal"],
        outputs: &["agreement-verdict", "admissible-action"],
        subscribes: &[crate::data_service::DataTopic::Context, crate::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::permission_floor::{PermissionActor, PermissionPolicy, PermissionVerdict};

/// Independent observation modality contributing to multi-view agreement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SensorViewKind {
    /// Optical character recognition (e.g., WinRT OCR / PP-OCRv5).
    Ocr,
    /// Template / ZNCC / chroma ROI match.
    Template,
    /// Per-PID WASAPI Goertzel audio cue.
    AudioCue,
    /// Multi-frame temporal consistency check (`Frame_t ∩ Frame_{t+1}`).
    TemporalFrame,
    /// Structured desktop UIA / read-only UI tree.
    UiTree,
}

/// Single observation reported by one sensor modality.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorViewObservation {
    /// Independent modality producing this view.
    pub view: SensorViewKind,
    /// Normalized fact label observed (trimmed, case-sensitive).
    pub value_label: String,
    /// Monotonic fact revision number.
    pub revision: u64,
    /// Optional session identifier; views from different sessions can never confirm each other.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Optional capture timestamp (`ms`) for cross-modality freshness checks.
    #[serde(default)]
    pub capture_ms: Option<u64>,
    /// Optional upstream frame/observation ID to detect two views derived from one stale frame.
    #[serde(default)]
    pub source_observation_id: Option<String>,
}

/// Explicit freshness and independence policy for [`evaluate_multiview_agreement_with_policy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiViewAgreementPolicy {
    /// Minimum distinct modalities required for `Confirmed`.
    pub min_distinct_views: usize,
    /// Maximum allowed revision spread (`max_rev - min_rev`) across agreeing views.
    pub max_revision_skew: u64,
    /// Maximum allowed `capture_ms` spread (`max_ms - min_ms`) when timestamps are present.
    pub max_capture_skew_ms: u64,
    /// When `true`, views sharing an identical `source_observation_id` count as one source.
    pub require_distinct_source_observations: bool,
}

impl Default for MultiViewAgreementPolicy {
    fn default() -> Self {
        Self {
            min_distinct_views: 2,
            max_revision_skew: 4,
            max_capture_skew_ms: 250,
            require_distinct_source_observations: false,
        }
    }
}

/// First-class `UQ-DAAAM` agreement verdict (`Confirmed` vs explicit `Unknown`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MultiViewVerdict {
    /// Independent modalities agreed on `value_label`.
    Confirmed {
        /// Agreed label.
        value_label: String,
        /// Number of distinct agreeing modalities.
        agreeing_views: usize,
    },
    /// Insufficient distinct views, stale skew, or conflicting labels — fail closed as `Unknown`.
    Unknown {
        /// Human-readable reason for uncertainty.
        reason: String,
        /// Distinct labels seen across modalities.
        distinct_labels: Vec<String>,
    },
}

/// Evaluates independent sensor views for agreement using default freshness bounds
/// (`max_revision_skew = 4`, `max_capture_skew_ms = 250`).
#[must_use]
pub fn evaluate_multiview_agreement(
    views: &[SensorViewObservation],
    min_distinct_views: usize,
) -> MultiViewVerdict {
    evaluate_multiview_agreement_with_policy(
        views,
        &MultiViewAgreementPolicy {
            min_distinct_views,
            ..MultiViewAgreementPolicy::default()
        },
    )
}

/// Evaluates independent sensor views under an explicit [`MultiViewAgreementPolicy`] without
/// trusting raw neural confidence.
#[must_use]
pub fn evaluate_multiview_agreement_with_policy(
    views: &[SensorViewObservation],
    policy: &MultiViewAgreementPolicy,
) -> MultiViewVerdict {
    let required = policy.min_distinct_views.max(1);
    let mut by_label: BTreeMap<String, BTreeSet<SensorViewKind>> = BTreeMap::new();
    let mut sessions: BTreeSet<&str> = BTreeSet::new();
    let mut min_rev: Option<u64> = None;
    let mut max_rev: Option<u64> = None;
    let mut min_cap_ms: Option<u64> = None;
    let mut max_cap_ms: Option<u64> = None;
    let mut distinct_sources: BTreeSet<&str> = BTreeSet::new();
    let mut source_tagged_count = 0usize;

    for obs in views {
        let label = obs.value_label.trim();
        if label.is_empty() {
            continue;
        }
        if let Some(sid) = obs
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sessions.insert(sid);
        }
        min_rev = Some(min_rev.map_or(obs.revision, |m| m.min(obs.revision)));
        max_rev = Some(max_rev.map_or(obs.revision, |m| m.max(obs.revision)));
        if let Some(ts) = obs.capture_ms {
            min_cap_ms = Some(min_cap_ms.map_or(ts, |m| m.min(ts)));
            max_cap_ms = Some(max_cap_ms.map_or(ts, |m| m.max(ts)));
        }
        if let Some(src) = obs
            .source_observation_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            distinct_sources.insert(src);
            source_tagged_count += 1;
        }
        by_label
            .entry(label.to_string())
            .or_default()
            .insert(obs.view);
    }

    if by_label.is_empty() {
        return MultiViewVerdict::Unknown {
            reason: "no non-empty sensor observations".to_string(),
            distinct_labels: Vec::new(),
        };
    }

    let distinct_labels: Vec<String> = by_label.keys().cloned().collect();
    if sessions.len() > 1 {
        return MultiViewVerdict::Unknown {
            reason: format!("session_id mismatch across {} sessions", sessions.len()),
            distinct_labels,
        };
    }
    if let (Some(lo), Some(hi)) = (min_rev, max_rev) {
        let skew = hi.saturating_sub(lo);
        if skew > policy.max_revision_skew {
            return MultiViewVerdict::Unknown {
                reason: format!(
                    "revision skew {skew} exceeds max_revision_skew {}",
                    policy.max_revision_skew
                ),
                distinct_labels,
            };
        }
    }
    if let (Some(lo), Some(hi)) = (min_cap_ms, max_cap_ms) {
        let skew = hi.saturating_sub(lo);
        if skew > policy.max_capture_skew_ms {
            return MultiViewVerdict::Unknown {
                reason: format!(
                    "capture_ms skew {skew} exceeds max_capture_skew_ms {}",
                    policy.max_capture_skew_ms
                ),
                distinct_labels,
            };
        }
    }
    if policy.require_distinct_source_observations
        && source_tagged_count >= required
        && distinct_sources.len() < required
    {
        return MultiViewVerdict::Unknown {
            reason: format!(
                "only {} distinct source observation(s); {} independent sources required",
                distinct_sources.len(),
                required
            ),
            distinct_labels,
        };
    }
    if by_label.len() > 1 {
        return MultiViewVerdict::Unknown {
            reason: format!(
                "conflicting multi-view labels ({} distinct labels)",
                by_label.len()
            ),
            distinct_labels,
        };
    }

    if let Some((label, modalities)) = by_label.into_iter().next() {
        if modalities.len() >= required {
            return MultiViewVerdict::Confirmed {
                value_label: label,
                agreeing_views: modalities.len(),
            };
        }
        return MultiViewVerdict::Unknown {
            reason: format!(
                "only {} distinct modality(ies) agreed; {} required",
                modalities.len(),
                required
            ),
            distinct_labels: alloc::vec![label],
        };
    }

    MultiViewVerdict::Unknown {
        reason: "no agreeing views".to_string(),
        distinct_labels: Vec::new(),
    }
}

/// Result of `HardFlow`-style final-action constraint projection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HardFlowProjectionResult {
    /// Proposed action is permitted and in the admissible set; dispatched unchanged.
    AdmittedUnchanged {
        /// Admitted action ID.
        action: String,
    },
    /// Proposed action was outside the admissible set and projected onto a permitted safe fallback.
    ProjectedToSafe {
        /// Original unconstrained proposal.
        original_action: String,
        /// Safe admissible fallback selected.
        projected_action: String,
        /// Explicit GlassBox reason for projection.
        reason: String,
    },
    /// Action violated `FLOOR_DENIED_ACTIONS`, `PermissionPolicy`, or had no admissible fallback.
    Withheld {
        /// Original proposal.
        original_action: String,
        /// Explicit GlassBox reason for withholding.
        reason: String,
    },
}

/// Projects an unconstrained candidate proposal through the final hard safety boundary
/// (`FLOOR_DENIED_ACTIONS` → `PermissionPolicy` → `admissible_actions`).
#[must_use]
pub fn project_proposal_to_admissible_action(
    proposed_action: &str,
    admissible_actions: &[String],
    safe_fallback: Option<&str>,
    policy: &PermissionPolicy,
    actor: &PermissionActor,
) -> HardFlowProjectionResult {
    let trimmed = proposed_action.trim();
    if trimmed.is_empty() {
        return HardFlowProjectionResult::Withheld {
            original_action: String::new(),
            reason: "empty proposed action".to_string(),
        };
    }

    // Hard floor: banned or policy-denied actions are NEVER projected — always Withheld.
    if PermissionPolicy::is_floor_denied(trimmed) {
        return HardFlowProjectionResult::Withheld {
            original_action: trimmed.to_string(),
            reason: "floor_denied action cannot be admitted or projected".to_string(),
        };
    }
    if policy.evaluate(actor, trimmed) == PermissionVerdict::Deny {
        return HardFlowProjectionResult::Withheld {
            original_action: trimmed.to_string(),
            reason: "permission policy denied proposed action".to_string(),
        };
    }

    if admissible_actions.iter().any(|a| a == trimmed) {
        return HardFlowProjectionResult::AdmittedUnchanged {
            action: trimmed.to_string(),
        };
    }

    if let Some(fb) = safe_fallback.map(str::trim).filter(|s| !s.is_empty()) {
        if !PermissionPolicy::is_floor_denied(fb)
            && policy.evaluate(actor, fb) != PermissionVerdict::Deny
            && admissible_actions.iter().any(|a| a == fb)
        {
            return HardFlowProjectionResult::ProjectedToSafe {
                original_action: trimmed.to_string(),
                projected_action: fb.to_string(),
                reason: "proposed action outside admissible set; projected to safe fallback"
                    .to_string(),
            };
        }
    }

    HardFlowProjectionResult::Withheld {
        original_action: trimmed.to_string(),
        reason: "proposed action outside admissible set and no permitted fallback available"
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiview_agreement_confirms_consensus_and_marks_conflicts_or_singletons_unknown() {
        let obs = |view, label: &str, rev| SensorViewObservation {
            view,
            value_label: label.into(),
            revision: rev,
            session_id: Some("sess-1".into()),
            capture_ms: Some(1_000),
            source_observation_id: None,
        };
        let agree = alloc::vec![
            obs(SensorViewKind::Ocr, "combat_ready", 7),
            obs(SensorViewKind::Template, "combat_ready", 7),
        ];
        assert_eq!(
            evaluate_multiview_agreement(&agree, 2),
            MultiViewVerdict::Confirmed {
                value_label: "combat_ready".into(),
                agreeing_views: 2,
            }
        );

        // Regression for AUDIT.md probe: revision 7 vs 900 must NOT confirm stale agreement.
        let skewed = alloc::vec![
            obs(SensorViewKind::Ocr, "Continue", 7),
            obs(SensorViewKind::UiTree, "Continue", 900),
        ];
        assert!(matches!(
            evaluate_multiview_agreement(&skewed, 2),
            MultiViewVerdict::Unknown { ref reason, .. } if reason.contains("revision skew")
        ));

        // Mismatched session_id must fail closed as Unknown.
        let mut cross_sess = agree.clone();
        cross_sess[1].session_id = Some("sess-2".into());
        assert!(matches!(
            evaluate_multiview_agreement(&cross_sess, 2),
            MultiViewVerdict::Unknown { ref reason, .. } if reason.contains("session_id mismatch")
        ));

        // Same source_observation_id when distinct sources are required must fail closed.
        let mut same_frame = agree.clone();
        same_frame[0].source_observation_id = Some("frame-42".into());
        same_frame[1].source_observation_id = Some("frame-42".into());
        let strict_pol = MultiViewAgreementPolicy {
            require_distinct_source_observations: true,
            ..MultiViewAgreementPolicy::default()
        };
        assert!(matches!(
            evaluate_multiview_agreement_with_policy(&same_frame, &strict_pol),
            MultiViewVerdict::Unknown { ref reason, .. } if reason.contains("distinct source")
        ));

        let conflict = alloc::vec![
            obs(SensorViewKind::Ocr, "combat_ready", 2),
            obs(SensorViewKind::Template, "modal_popup", 2),
        ];
        assert!(matches!(
            evaluate_multiview_agreement(&conflict, 2),
            MultiViewVerdict::Unknown { .. }
        ));
    }

    #[test]
    fn hardflow_projection_withholds_floor_denied_and_projects_out_of_set_to_safe_fallback() {
        let mut policy = PermissionPolicy::default_runtime_policy().expect("default policy");
        policy.add_rule_str("allow * *").expect("wildcard");
        let admissible = alloc::vec!["cast:meteor".to_string(), "pass".to_string()];

        // Floor-denied action is NEVER projected, always Withheld.
        let banned = project_proposal_to_admissible_action(
            "crown_shop_purchase",
            &admissible,
            Some("pass"),
            &policy,
            &PermissionActor::Human,
        );
        assert!(matches!(banned, HardFlowProjectionResult::Withheld { .. }));

        // Out-of-set benign proposal projects to safe admissible fallback "pass".
        let projected = project_proposal_to_admissible_action(
            "cast:unlisted_spell",
            &admissible,
            Some("pass"),
            &policy,
            &PermissionActor::Human,
        );
        assert_eq!(
            projected,
            HardFlowProjectionResult::ProjectedToSafe {
                original_action: "cast:unlisted_spell".into(),
                projected_action: "pass".into(),
                reason: "proposed action outside admissible set; projected to safe fallback".into(),
            }
        );

        // In-set permitted action is admitted unchanged.
        let admitted = project_proposal_to_admissible_action(
            "cast:meteor",
            &admissible,
            Some("pass"),
            &policy,
            &PermissionActor::Human,
        );
        assert_eq!(
            admitted,
            HardFlowProjectionResult::AdmittedUnchanged {
                action: "cast:meteor".into(),
            }
        );
    }
}
