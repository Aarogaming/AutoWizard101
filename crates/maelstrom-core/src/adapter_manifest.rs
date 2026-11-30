//! `adapter_manifest`: Game-neutral, self-describing `AdapterManifest` + `Skeleton` schema v0.
//!
//! Separates Maelstrom Core (planning, scheduling, capture/OCR/audio, learning) from each game's
//! "Reality Fabric" (inherited skills, typed data providers, abstract-intent function bindings,
//! and mutable skeleton slots with `Candidate -> Verified` promotion and last-known-good rollback).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::mimicry::{BindingStatus, BindingTrigger};
use crate::ontology::ProvenanceOrigin;

/// Safety reversibility tier enforced before any card or slot can actuate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReversibilityTier {
    #[default]
    Reversible,
    Costly,
    Irreversible,
}

/// How an adapter supplies a typed semantic fact into Maelstrom's DataHub.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SensorBinding {
    OcrRegion {
        roi_key: String,
        #[serde(default)]
        phases: Vec<String>,
    },
    BarGauge {
        roi_key: String,
        orientation: String,
        #[serde(default)]
        phases: Vec<String>,
    },
    TemplateMatch {
        template_id: String,
        min_confidence: f64,
        #[serde(default)]
        phases: Vec<String>,
    },
    AudioCue {
        cue_id: String,
        #[serde(default)]
        phases: Vec<String>,
    },
    AdapterHook {
        provider_id: String,
        #[serde(default)]
        phases: Vec<String>,
    },
}

/// Maps a semantic card intent (e.g., `MoveForward`, `Interact`) to a concrete input binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionBinding {
    pub trigger: BindingTrigger,
    pub revision: u32,
    pub status: BindingStatus,
    pub provenance: ProvenanceOrigin,
    #[serde(default)]
    pub reversibility: ReversibilityTier,
    #[serde(default)]
    pub dependent_cards: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedSlotObservation {
    pub failed_revision: u32,
    pub reason: String,
    pub timestamp_ms: u64,
}

/// Mutable learning slot on an adapter skeleton tracking active binding, last-known-good
/// revision, failed observations, and dependent cards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkeletonSlotState {
    pub slot_kind: String,
    pub status: BindingStatus,
    pub active_revision: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_known_good_revision: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_trigger: Option<BindingTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_known_good_trigger: Option<BindingTrigger>,
    pub provenance: ProvenanceOrigin,
    #[serde(default)]
    pub reversibility: ReversibilityTier,
    #[serde(default)]
    pub failed_observations: Vec<FailedSlotObservation>,
    #[serde(default)]
    pub dependent_cards: Vec<String>,
}

/// Versioned, self-describing adapter manifest (schema v0 / `schema_version = 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterManifest {
    pub schema_version: u32,
    pub game_id: String,
    pub pack_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archetype: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_compat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_build_fingerprint: Option<String>,
    #[serde(default)]
    pub default_reversibility: ReversibilityTier,
    #[serde(default)]
    pub keep_out_semantics: Vec<String>,
    #[serde(default)]
    pub inherits_skills: Vec<String>,
    #[serde(default)]
    pub provides_data: BTreeMap<String, SensorBinding>,
    #[serde(default)]
    pub requires_functions: BTreeMap<String, FunctionBinding>,
    #[serde(default)]
    pub skeleton_slots: BTreeMap<String, SkeletonSlotState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    Invalid(String),
}

impl AdapterManifest {
    pub const SCHEMA_VERSION: u32 = 1;
    pub const MAX_JSON_BYTES: usize = 65_536;

    pub fn from_json(json: &str) -> Result<Self, ManifestError> {
        if json.len() > Self::MAX_JSON_BYTES {
            return Err(ManifestError::Invalid("Manifest exceeds 64 KiB limit".into()));
        }
        let manifest: Self = serde_json::from_str(json)
            .map_err(|e| ManifestError::Invalid(format!("JSON parse error: {e}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema_version != Self::SCHEMA_VERSION {
            return Err(ManifestError::Invalid(format!(
                "Unsupported schema_version: expected {}, got {}",
                Self::SCHEMA_VERSION,
                self.schema_version
            )));
        }
        if self.game_id.trim().is_empty()
            || !self
                .game_id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(ManifestError::Invalid(
                "game_id must be non-empty lowercase alphanumeric, '-' or '_'".into(),
            ));
        }
        if self.pack_revision.trim().is_empty() {
            return Err(ManifestError::Invalid("pack_revision must be non-empty".into()));
        }
        if let Some(arch) = &self.archetype {
            if !matches!(
                arch.as_str(),
                "3d-action" | "macro-ui" | "turn-based" | "desktop" | "browser-portal"
            ) {
                return Err(ManifestError::Invalid(format!(
                    "unsupported archetype '{arch}'"
                )));
            }
        }
        if let Some(compat) = &self.engine_compat {
            if compat.trim().is_empty() {
                return Err(ManifestError::Invalid("engine_compat cannot be blank".into()));
            }
        }
        if let Some(fp) = &self.game_build_fingerprint {
            if fp.trim().is_empty() {
                return Err(ManifestError::Invalid(
                    "game_build_fingerprint cannot be blank".into(),
                ));
            }
        }
        for label in &self.keep_out_semantics {
            if label.trim().is_empty() {
                return Err(ManifestError::Invalid(
                    "keep_out_semantics cannot contain blank entries".into(),
                ));
            }
        }
        for skill in &self.inherits_skills {
            if skill.trim().is_empty() {
                return Err(ManifestError::Invalid("inherits_skills cannot contain blank entries".into()));
            }
        }
        for (fact_key, sensor) in &self.provides_data {
            if fact_key.trim().is_empty() {
                return Err(ManifestError::Invalid("provides_data key cannot be empty".into()));
            }
            if let SensorBinding::TemplateMatch { min_confidence, .. } = sensor {
                if !min_confidence.is_finite() || *min_confidence <= 0.0 || *min_confidence > 1.0 {
                    return Err(ManifestError::Invalid(format!(
                        "provides_data '{fact_key}' has invalid min_confidence"
                    )));
                }
            }
        }
        for (intent, binding) in &self.requires_functions {
            if intent.trim().is_empty() || binding.revision == 0 {
                return Err(ManifestError::Invalid(format!(
                    "requires_functions '{intent}' must have non-empty name and revision >= 1"
                )));
            }
        }
        for (slot_name, slot) in &self.skeleton_slots {
            if slot_name.trim().is_empty() || slot.slot_kind.trim().is_empty() {
                return Err(ManifestError::Invalid(
                    "skeleton_slots key and slot_kind must be non-empty".into(),
                ));
            }
        }
        Ok(())
    }

    /// Promotes a `Candidate` skeleton slot to `Verified`, recording it as last-known-good
    /// and mirroring the verified trigger into `requires_functions` if present.
    pub fn promote_skeleton_slot(&mut self, slot_name: &str) -> bool {
        let Some(slot) = self.skeleton_slots.get_mut(slot_name) else {
            return false;
        };
        slot.status = BindingStatus::Verified;
        slot.last_known_good_revision = Some(slot.active_revision);
        slot.last_known_good_trigger = slot.active_trigger;
        if let Some(trigger) = slot.active_trigger {
            self.requires_functions.insert(
                slot_name.to_string(),
                FunctionBinding {
                    trigger,
                    revision: slot.active_revision,
                    status: BindingStatus::Verified,
                    provenance: slot.provenance,
                    reversibility: slot.reversibility,
                    dependent_cards: slot.dependent_cards.clone(),
                },
            );
        }
        true
    }

    /// Records a failure on `slot_name`, restores last-known-good revision/trigger when available,
    /// and returns the dependent cards affected by the rollback.
    pub fn rollback_skeleton_slot(
        &mut self,
        slot_name: &str,
        reason: impl Into<String>,
        timestamp_ms: u64,
    ) -> Option<(Option<u32>, Vec<String>)> {
        let slot = self.skeleton_slots.get_mut(slot_name)?;
        slot.failed_observations.push(FailedSlotObservation {
            failed_revision: slot.active_revision,
            reason: reason.into(),
            timestamp_ms,
        });
        let restored = if let (Some(lkg_rev), Some(lkg_trig)) =
            (slot.last_known_good_revision, slot.last_known_good_trigger)
        {
            slot.active_revision = lkg_rev;
            slot.active_trigger = Some(lkg_trig);
            slot.status = BindingStatus::Verified;
            self.requires_functions.insert(
                slot_name.to_string(),
                FunctionBinding {
                    trigger: lkg_trig,
                    revision: lkg_rev,
                    status: BindingStatus::Verified,
                    provenance: slot.provenance,
                    reversibility: slot.reversibility,
                    dependent_cards: slot.dependent_cards.clone(),
                },
            );
            Some(lkg_rev)
        } else {
            slot.status = BindingStatus::RolledBack;
            None
        };
        Some((restored, slot.dependent_cards.clone()))
    }
}
