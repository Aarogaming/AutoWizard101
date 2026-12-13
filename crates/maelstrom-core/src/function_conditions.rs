#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `function_conditions`: preconditions and effects on `requires_functions`, written as
//! skeleton tag paths (neutral slot 8, `docs/PACK_SKELETON_MAP.md` section 5).
//!
//! A pack's key primitives (W101 `primitives.json`) say, for each key, which screen states
//! must hold before it is pressed (`requires: {"menu": false}`) and which should change
//! after (`expectChanged: ["loading"]`). Those flag names are game words. A
//! [`ConditionMountSpec`] in `lexicon.json` `condition_mounts` maps each flag to a skeleton
//! tag (`"menu": "/ui/modals/primary_window#obs.ui.modal_open"`), and [`decode_conditions`]
//! turns every primitive into [`FunctionConditions`]: `Xic`/`Xio` contacts a rung or the
//! dispatcher checks before the press, and the tags a verifier watches after it.
//!
//! A primitive is bound to the manifest function whose trigger is the same key, so the
//! conditions attach to `requires_functions` without the pack naming Rust types.
//!
//! Fails closed: a flag with no mapped tag leaves the function inadmissible
//! ([`FunctionConditions::admissible`] is false), and an absent tag satisfies no contact
//! (`tag_db::is_vital_tag`), so a press is never cleared on a state nobody reads.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::adapter_manifest::AdapterManifest;
use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::knowledge_tables::is_pack_file_name;
use crate::ladder_logic::LadderContact;
use crate::mimicry::{BindingStatus, BindingTrigger};
use crate::native_lexicon::is_skeleton_tag_name;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.lexicon.function-conditions",
        inputs: &[
            "condition-mounts",
            "pack-primitive-files",
            "adapter-manifest",
        ],
        outputs: &["function-preconditions", "function-effects"],
        subscribes: &[DataTopic::Knowledge],
        publishes: &[DataTopic::Governance],
    }],
    calls: &["core.plc.tag-database"],
};

/// Primitives one mount may hold; a pack lists a handful of keys.
pub const MAX_PRIMITIVES: usize = 128;

/// One pack primitive file mounted as function conditions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionMountSpec {
    /// Game-local mount identifier.
    pub mount_id: String,
    /// Pack file name, read from the pack's own directory.
    pub source: String,
    /// JSON pointer to the primitive array.
    pub records: String,
    /// Game flag name to skeleton tag (`<path>#<label>`).
    pub flags: BTreeMap<String, String>,
    /// Qualification trust status of the mapping.
    pub status: BindingStatus,
}

impl ConditionMountSpec {
    /// Checks the mount's names and that every mapped tag is a skeleton tag.
    pub fn validate(&self) -> Result<(), String> {
        let m = &self.mount_id;
        if m.trim().is_empty() {
            return Err("condition mount needs a mount_id".into());
        }
        if !is_pack_file_name(&self.source) {
            return Err(format!(
                "condition mount '{m}' source '{}' must be a pack file name",
                self.source
            ));
        }
        if !self.records.starts_with('/') {
            return Err(format!(
                "condition mount '{m}' records must be a JSON pointer"
            ));
        }
        if let Some((flag, tag)) = self.flags.iter().find(|(_, t)| !is_skeleton_tag_name(t)) {
            return Err(format!(
                "condition mount '{m}' flag '{flag}' maps to '{tag}', not a <path>#<label> tag"
            ));
        }
        Ok(())
    }
}

/// One primitive's conditions, bound to a manifest function when one shares its key.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FunctionConditions {
    /// The primitive's pack id (`w101.interact`).
    pub primitive_id: String,
    /// The `requires_functions` key with the same trigger, if the manifest declares one.
    pub function: Option<String>,
    /// Contacts that must all pass before the press.
    pub preconditions: Vec<LadderContact>,
    /// Tags expected to change after the press.
    pub effects: Vec<String>,
    /// Precondition flags with no mapped tag.
    pub unmapped: Vec<String>,
}

impl FunctionConditions {
    /// Whether every precondition flag is mapped; an unmapped one can never be checked.
    #[must_use]
    pub fn admissible(&self) -> bool {
        self.unmapped.is_empty()
    }

    /// Whether the press is cleared on this tag image: admissible and every contact passes.
    #[must_use]
    pub fn cleared(&self, tags: &BTreeMap<String, f64>) -> bool {
        self.admissible() && self.preconditions.iter().all(|c| c.evaluate(tags))
    }

    /// The press's expected effects as predictions for [`crate::prediction_ledger`]: each
    /// effect tag `Changes` within `horizon_ms`, with `probability`. Scored against the base
    /// rate of the tag changing anyway, they show whether the press, not chance, moved it
    /// (`PROP-PREDICTION-LEDGER-01`).
    #[must_use]
    pub fn effect_predictions(
        &self,
        horizon_ms: u64,
        probability: f64,
    ) -> Vec<crate::prediction_ledger::PredictionRequest> {
        let predictor = format!("effects.{}", self.primitive_id);
        self.effects
            .iter()
            .map(|tag| crate::prediction_ledger::PredictionRequest {
                predictor: predictor.clone(),
                tag: tag.clone(),
                event: crate::prediction_ledger::TagEvent::Changes,
                horizon_ms,
                probability,
                basis: alloc::vec![format!("press:{}", self.primitive_id)],
            })
            .collect()
    }
}

/// Win32 virtual-key code for a primitive key name: `A`-`Z` and `0`-`9` are their ASCII
/// codes, named keys follow the `VK_*` table in `WinUser.h`. `None` for names outside it.
#[must_use]
pub fn virtual_key(name: &str) -> Option<u32> {
    let upper = name.to_ascii_uppercase();
    if let [b] = upper.as_bytes() {
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(u32::from(*b));
        }
    }
    if let Some(n) = upper.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        // VK_F1 = 0x70 through VK_F12 = 0x7B.
        return (1..=12).contains(&n).then(|| 0x6F + n);
    }
    Some(match upper.as_str() {
        "BACKSPACE" => 0x08,
        "TAB" => 0x09,
        "ENTER" | "RETURN" => 0x0D,
        "ESCAPE" | "ESC" => 0x1B,
        "SPACE" => 0x20,
        "PAGEUP" => 0x21,
        "PAGEDOWN" => 0x22,
        "END" => 0x23,
        "HOME" => 0x24,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        "DELETE" => 0x2E,
        _ => return None,
    })
}

fn bound_function(manifest: &AdapterManifest, vk: Option<u32>) -> Option<String> {
    let vk = vk?;
    manifest
        .requires_functions
        .iter()
        .find(|(_, b)| b.trigger == BindingTrigger::Key(vk))
        .map(|(name, _)| name.clone())
}

/// Every primitive in `doc` as [`FunctionConditions`], bound against `manifest`.
pub fn decode_conditions(
    spec: &ConditionMountSpec,
    doc: &Value,
    manifest: &AdapterManifest,
) -> Result<Vec<FunctionConditions>, String> {
    spec.validate()?;
    let m = &spec.mount_id;
    let rows = doc
        .pointer(&spec.records)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("condition mount '{m}': no array at '{}'", spec.records))?;
    if rows.len() > MAX_PRIMITIVES {
        return Err(format!("condition mount '{m}': {} primitives", rows.len()));
    }
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let id = row
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("condition mount '{m}': a primitive has no id"))?;
        let key = row.get("key").and_then(Value::as_str).unwrap_or_default();
        let mut unmapped = Vec::new();
        let mut preconditions = Vec::new();
        if let Some(requires) = row.get("requires").and_then(Value::as_object) {
            for (flag, want) in requires {
                let want = want.as_bool().ok_or_else(|| {
                    format!("condition mount '{m}': '{id}' requires.{flag} is not a bool")
                })?;
                match spec.flags.get(flag) {
                    Some(tag) if want => {
                        preconditions.push(LadderContact::Xic { tag: tag.clone() })
                    }
                    Some(tag) => preconditions.push(LadderContact::Xio { tag: tag.clone() }),
                    None => unmapped.push(flag.clone()),
                }
            }
        }
        let mut effects = Vec::new();
        for flag in row
            .get("expectChanged")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            // An unmapped effect only weakens verification; it does not block the press.
            if let Some(tag) = spec.flags.get(flag) {
                effects.push(tag.clone());
            }
        }
        out.push(FunctionConditions {
            primitive_id: String::from(id),
            function: bound_function(manifest, virtual_key(key)),
            preconditions,
            effects,
            unmapped,
        });
    }
    Ok(out)
}
