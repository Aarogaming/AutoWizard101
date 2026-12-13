//! `adapter_manifest`: Game-neutral, self-describing `AdapterManifest` + `Skeleton` schema v0.
//!
//! Separates Maelstrom Core (planning, scheduling, capture/OCR/audio, learning) from each game's
//! "Reality Fabric" (inherited skills, typed data providers, abstract-intent function bindings,
//! and mutable skeleton slots with `Candidate -> Verified` promotion and last-known-good rollback).

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.adapter.manifest",
        inputs: &["adapter-manifest-json"],
        outputs: &["validated-manifest"],
        subscribes: &[crate::data_service::DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &[],
};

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
            return Err(ManifestError::Invalid(
                "Manifest exceeds 64 KiB limit".into(),
            ));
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
            return Err(ManifestError::Invalid(
                "pack_revision must be non-empty".into(),
            ));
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
                return Err(ManifestError::Invalid(
                    "engine_compat cannot be blank".into(),
                ));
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
                return Err(ManifestError::Invalid(
                    "inherits_skills cannot contain blank entries".into(),
                ));
            }
        }
        for (fact_key, sensor) in &self.provides_data {
            if fact_key.trim().is_empty() {
                return Err(ManifestError::Invalid(
                    "provides_data key cannot be empty".into(),
                ));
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

    /// The binding a calibration trial may exercise under `name`: the `requires_functions`
    /// entry, or else a skeleton slot with an active trigger, at the slot's own status. A slot
    /// is a Candidate until measured; calibration is how it is measured, so `Calibrate` must be
    /// able to dispatch it (`OnboardPermissionMode::may_dispatch` still decides). The slot is
    /// not promoted here and `Play` still refuses anything short of `Verified`.
    pub fn calibration_binding(&self, name: &str) -> Option<FunctionBinding> {
        if let Some(b) = self.requires_functions.get(name) {
            return Some(b.clone());
        }
        let slot = self.skeleton_slots.get(name)?;
        Some(FunctionBinding {
            trigger: slot.active_trigger?,
            revision: slot.active_revision,
            status: slot.status,
            provenance: slot.provenance,
            reversibility: slot.reversibility,
            dependent_cards: slot.dependent_cards.clone(),
        })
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

    /// Generates typed fact catalog definitions from `provides_data` (`PROP-FACTS-01`).
    pub fn build_fact_definitions(&self) -> Vec<AdapterFactDefinition> {
        self.provides_data
            .iter()
            .map(|(fact_id, sensor)| {
                let (value_kind, source_kind) = match sensor {
                    SensorBinding::BarGauge { .. } => ("ratio_f64", "bar_gauge"),
                    SensorBinding::OcrRegion { .. } => ("text_string", "ocr_region"),
                    SensorBinding::TemplateMatch { .. } => ("confidence_bool", "template_match"),
                    SensorBinding::AudioCue { .. } => ("cue_event", "audio_cue"),
                    SensorBinding::AdapterHook { .. } => ("structured_json", "adapter_hook"),
                };
                AdapterFactDefinition {
                    fact_id: fact_id.clone(),
                    game_id: self.game_id.clone(),
                    value_kind,
                    source_kind,
                }
            })
            .collect()
    }

    /// Fail-closed check for `PROP-ATTACH-01`: requires a pinned non-`"auto"` build fingerprint
    /// before live qualification or actuation is permitted.
    pub fn validate_live_qualification_ready(&self) -> Result<(), String> {
        let fp = self
            .game_build_fingerprint
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        if fp.is_empty() || fp.eq_ignore_ascii_case("auto") {
            return Err(format!(
                "game '{}' has unpinned game_build_fingerprint ('{}'); pin before live attach",
                self.game_id,
                if fp.is_empty() { "<none>" } else { fp }
            ));
        }
        Ok(())
    }

    /// Pins `game_build_fingerprint` to `<edition_tag>-sha256:<64hex>` from a verified read-only
    /// executable SHA-256 digest (`PROP-ATTACH-01`), without promoting any `Candidate` slots.
    pub fn pin_build_fingerprint(
        &mut self,
        edition_tag: &str,
        exe_sha256_hex: &str,
    ) -> Result<String, String> {
        let edition = edition_tag.trim();
        if edition.is_empty() || edition.eq_ignore_ascii_case("auto") {
            return Err("edition_tag must be a non-empty non-'auto' identifier".into());
        }
        let sha = exe_sha256_hex.trim();
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("exe_sha256_hex must be a 64-character hex SHA-256 digest".into());
        }
        let pinned = alloc::format!("{edition}-sha256:{}", sha.to_ascii_lowercase());
        self.game_build_fingerprint = Some(pinned.clone());
        self.validate_live_qualification_ready()?;
        Ok(pinned)
    }

    /// Detects common `3d-action` keymap anomalies (`PROP-KEYMAP-01`), such as inverted
    /// `Sprint` (`LCtrl`/162) vs `Sneak` (`LShift`/160) across `requires_functions` or
    /// `skeleton_slots`, or missing `TurnCamera`.
    pub fn detect_3d_action_keymap_anomalies(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.archetype.as_deref() != Some("3d-action") {
            return warnings;
        }
        let lookup_key_trigger = |intent: &str| -> Option<u32> {
            self.requires_functions
                .get(intent)
                .map(|b| b.trigger)
                .or_else(|| {
                    self.skeleton_slots
                        .get(intent)
                        .and_then(|s| s.active_trigger)
                })
                .and_then(|trig| match trig {
                    BindingTrigger::Key(k) => Some(k),
                    _ => None,
                })
        };
        let sprint_key = lookup_key_trigger("Sprint");
        let sneak_key = lookup_key_trigger("Sneak");
        if sprint_key == Some(162) && sneak_key == Some(160) {
            warnings.push(
                "Sprint (Key 162/LCtrl) and Sneak (Key 160/LShift) look inverted for standard 3d-action; verify edition before promotion".into(),
            );
        }
        if !self.requires_functions.contains_key("TurnCamera")
            && !self.skeleton_slots.contains_key("TurnCamera")
        {
            warnings.push("Missing TurnCamera intent (PROP-LOOK-01)".into());
        }
        warnings
    }
}

/// Canonical game-neutral physical trigger (`PROP-KEYMAP-01` / `PROP-LOOK-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "token", rename_all = "snake_case")]
pub enum CanonicalInputTrigger {
    KeyName(&'static str),
    MouseButton(&'static str),
    RelativeMouseDelta,
}

/// Normalizes numeric VK/mouse tokens (e.g. `"87"`, `"2"`) or key names into canonical tokens.
pub fn normalize_input_token(input_kind: &str, token: &str) -> Option<&'static str> {
    let trimmed = token.trim();
    if input_kind.eq_ignore_ascii_case("mouse") || input_kind.eq_ignore_ascii_case("MouseButton") {
        return match trimmed.to_ascii_uppercase().as_str() {
            "1" | "LEFT" | "MOUSE_LEFT" => Some("MOUSE_LEFT"),
            "2" | "RIGHT" | "MOUSE_RIGHT" => Some("MOUSE_RIGHT"),
            "3" | "MIDDLE" | "MOUSE_MIDDLE" => Some("MOUSE_MIDDLE"),
            _ => None,
        };
    }
    match trimmed.to_ascii_uppercase().as_str() {
        "87" | "W" => Some("W"),
        "83" | "S" => Some("S"),
        "65" | "A" => Some("A"),
        "68" | "D" => Some("D"),
        "32" | "SPACE" => Some("SPACE"),
        "160" | "16" | "LSHIFT" | "SHIFT" => Some("LSHIFT"),
        "162" | "17" | "LCTRL" | "CTRL" => Some("LCTRL"),
        "69" | "E" => Some("E"),
        "81" | "Q" => Some("Q"),
        "84" | "T" => Some("T"),
        "27" | "ESC" | "ESCAPE" => Some("ESC"),
        "49" | "1" => Some("1"),
        "50" | "2" => Some("2"),
        "51" | "3" => Some("3"),
        "52" | "4" => Some("4"),
        "53" | "5" => Some("5"),
        "54" | "6" => Some("6"),
        "55" | "7" => Some("7"),
        "56" | "8" => Some("8"),
        "57" | "9" => Some("9"),
        _ => None,
    }
}

/// Default archetype keymap (`Candidate` until verified by replay evidence, `PROP-KEYMAP-01`).
pub fn archetype_default_keymap(archetype: &str) -> Vec<(&'static str, CanonicalInputTrigger)> {
    if !archetype.eq_ignore_ascii_case("3d-action") {
        return Vec::new();
    }
    alloc::vec![
        ("MoveForward", CanonicalInputTrigger::KeyName("W")),
        ("MoveBackward", CanonicalInputTrigger::KeyName("S")),
        ("StrafeLeft", CanonicalInputTrigger::KeyName("A")),
        ("StrafeRight", CanonicalInputTrigger::KeyName("D")),
        ("TurnCamera", CanonicalInputTrigger::RelativeMouseDelta),
        ("Jump", CanonicalInputTrigger::KeyName("SPACE")),
        ("Sprint", CanonicalInputTrigger::KeyName("LSHIFT")),
        ("Sneak", CanonicalInputTrigger::KeyName("LCTRL")),
        ("Attack", CanonicalInputTrigger::MouseButton("MOUSE_LEFT")),
        (
            "Interact",
            CanonicalInputTrigger::MouseButton("MOUSE_RIGHT")
        ),
        ("Drop", CanonicalInputTrigger::KeyName("Q")),
        ("OpenInventory", CanonicalInputTrigger::KeyName("E")),
        ("Hotbar1", CanonicalInputTrigger::KeyName("1")),
        ("Hotbar2", CanonicalInputTrigger::KeyName("2")),
        ("Hotbar3", CanonicalInputTrigger::KeyName("3")),
        ("Hotbar4", CanonicalInputTrigger::KeyName("4")),
        ("Hotbar5", CanonicalInputTrigger::KeyName("5")),
        ("Hotbar6", CanonicalInputTrigger::KeyName("6")),
        ("Hotbar7", CanonicalInputTrigger::KeyName("7")),
        ("Hotbar8", CanonicalInputTrigger::KeyName("8")),
        ("Hotbar9", CanonicalInputTrigger::KeyName("9")),
        ("Pause", CanonicalInputTrigger::KeyName("ESC")),
        ("Chat", CanonicalInputTrigger::KeyName("T")),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedSkillProvider {
    pub skill_id: String,
    pub resolved: bool,
    pub rust_provider: &'static str,
}

/// Maps `inherits_skills` entries to concrete Rust providers (`PROP-FACTS-01`).
pub fn resolve_inherited_skills(skills: &[String]) -> Vec<ResolvedSkillProvider> {
    skills
        .iter()
        .map(|s| {
            let (resolved, provider) = match s.as_str() {
                "skill.locomotion.wasd3d" => (
                    true,
                    "maelstrom_platform::safe_input_actuator::SendInputScanCodeBackend",
                ),
                "skill.hud.ocr_prompts" => {
                    (true, "maelstrom_platform::winrt_ocr::recognize_bgra_text")
                }
                "skill.hud.bar_gauges" => (true, "maelstrom_core::signal_cv::HysteresisGate"),
                "skill.ui.slot_grid" => (true, "maelstrom_reflex::capture_service::CaptureService"),
                _ => (false, "unresolved"),
            };
            ResolvedSkillProvider {
                skill_id: s.clone(),
                resolved,
                rust_provider: provider,
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdapterFactDefinition {
    pub fact_id: String,
    pub game_id: String,
    pub value_kind: &'static str,
    pub source_kind: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skeleton_slot_is_a_calibration_binding_at_its_own_status() {
        let mc = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "t",
                "requires_functions": {
                    "MoveForward": { "trigger": { "Key": 87 }, "revision": 1, "status": "Verified", "provenance": "ManualSeed" }
                },
                "skeleton_slots": {
                    "Jump": { "slot_kind": "control_binding", "status": "Candidate", "active_revision": 2, "active_trigger": { "Key": 32 }, "provenance": "ManualSeed" },
                    "Unset": { "slot_kind": "control_binding", "status": "Candidate", "active_revision": 1, "provenance": "ManualSeed" }
                }
            }"#,
        )
        .expect("manifest");
        let fwd = mc.calibration_binding("MoveForward").expect("forward");
        assert_eq!(fwd.status, BindingStatus::Verified);
        let jump = mc.calibration_binding("Jump").expect("jump");
        assert_eq!(jump.status, BindingStatus::Candidate);
        assert_eq!(jump.trigger, BindingTrigger::Key(32));
        assert_eq!(jump.revision, 2);
        // No trigger yet, or no such name: nothing to dispatch.
        assert!(mc.calibration_binding("Unset").is_none());
        assert!(mc.calibration_binding("Fly").is_none());
        // Not promoted by the lookup.
        assert!(!mc.requires_functions.contains_key("Jump"));
    }
    #[test]
    fn normalizes_tokens_resolves_skills_and_builds_3d_action_keymap() {
        assert_eq!(normalize_input_token("key", "87"), Some("W"));

        // Verify skeleton_slots Sprint(162)/Sneak(160) anomaly detection & fingerprint pinning.
        let mut mc = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "mc-0.2.0",
                "archetype": "3d-action",
                "game_build_fingerprint": "auto",
                "skeleton_slots": {
                    "Sprint": { "slot_kind": "control_binding", "status": "Candidate", "active_revision": 1, "active_trigger": { "Key": 162 }, "provenance": "EmpiricalLiveObservation" },
                    "Sneak": { "slot_kind": "control_binding", "status": "Candidate", "active_revision": 1, "active_trigger": { "Key": 160 }, "provenance": "ManualSeed" }
                }
            }"#,
        )
        .unwrap();
        let anomalies = mc.detect_3d_action_keymap_anomalies();
        assert_eq!(anomalies.len(), 2);
        assert!(anomalies
            .iter()
            .any(|w| w.contains("Sprint (Key 162/LCtrl)")));
        assert!(mc.validate_live_qualification_ready().is_err());

        let pinned = mc
            .pin_build_fingerprint(
                "mc-java-1.21.4",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            )
            .unwrap();
        assert_eq!(
            pinned,
            "mc-java-1.21.4-sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(mc.validate_live_qualification_ready().is_ok());

        assert_eq!(
            normalize_input_token("MouseButton", "2"),
            Some("MOUSE_RIGHT")
        );
        assert_eq!(normalize_input_token("key", "999"), None);

        let keymap = archetype_default_keymap("3d-action");
        assert!(keymap.len() >= 20);
        assert!(keymap.iter().any(|(intent, trig)| *intent == "TurnCamera"
            && *trig == CanonicalInputTrigger::RelativeMouseDelta));

        let skills = resolve_inherited_skills(&[
            "skill.locomotion.wasd3d".into(),
            "skill.hud.ocr_prompts".into(),
            "skill.unknown".into(),
        ]);
        assert!(skills[0].resolved && skills[1].resolved && !skills[2].resolved);

        let mut unpinned = AdapterManifest::from_json(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"auto"}"#,
        )
        .unwrap();
        assert!(unpinned.validate_live_qualification_ready().is_err());
        unpinned.game_build_fingerprint = Some("mc-1.21.4-sha256:abc".into());
        assert!(unpinned.validate_live_qualification_ready().is_ok());

        let inverted = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "archetype": "3d-action",
                "requires_functions": {
                    "Sprint": { "trigger": { "Key": 162 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" },
                    "Sneak": { "trigger": { "Key": 160 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" }
                }
            }"#,
        )
        .unwrap();
        let warns = inverted.detect_3d_action_keymap_anomalies();
        assert_eq!(warns.len(), 2);
    }
}
