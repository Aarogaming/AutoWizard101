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
    /// Insufficient distinct views or conflicting labels — fail closed as explicit `Unknown`.
    Unknown {
        /// Human-readable reason for uncertainty.
        reason: String,
        /// Distinct labels seen across modalities.
        distinct_labels: Vec<String>,
    },
}

/// Evaluates independent sensor views for agreement without trusting raw neural confidence.
#[must_use]
pub fn evaluate_multiview_agreement(
    views: &[SensorViewObservation],
    min_distinct_views: usize,
) -> MultiViewVerdict {
    let required = min_distinct_views.max(1);
    let mut by_label: BTreeMap<String, BTreeSet<SensorViewKind>> = BTreeMap::new();
    for obs in views {
        let label = obs.value_label.trim();
        if label.is_empty() {
            continue;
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
        let agree = alloc::vec![
            SensorViewObservation {
                view: SensorViewKind::Ocr,
                value_label: "combat_ready".into(),
                revision: 1,
            },
            SensorViewObservation {
                view: SensorViewKind::Template,
                value_label: "combat_ready".into(),
                revision: 1,
            },
        ];
        assert_eq!(
            evaluate_multiview_agreement(&agree, 2),
            MultiViewVerdict::Confirmed {
                value_label: "combat_ready".into(),
                agreeing_views: 2,
            }
        );

        let conflict = alloc::vec![
            SensorViewObservation {
                view: SensorViewKind::Ocr,
                value_label: "combat_ready".into(),
                revision: 2,
            },
            SensorViewObservation {
                view: SensorViewKind::Template,
                value_label: "modal_popup".into(),
                revision: 2,
            },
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
