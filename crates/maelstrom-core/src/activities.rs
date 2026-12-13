#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `activities`: the `/activities/<id>` slot. A pack's activities (a minigame, fishing, a
//! farming procedure) as game-neutral records a card executor can fill in.
//!
//! An [`ActivityMountSpec`] in `lexicon.json` `activity_mounts` names a pack file, the JSON
//! pointer to its records, and the record shape. Four shapes exist, all neutral:
//! - [`ActivityShape::KernelSpecs`]: [`crate::maelstrom_vm::ActivitySpec`] records. A shared
//!   mechanical kernel (cue sequence, intercept lane, grid circuit, timed resource cycle,
//!   utility card combat) plus its wrapper fill-ins (enter, select, early exit, dismiss) and
//!   limits. W101's `activity_catalog.json` has this shape.
//! - [`ActivityShape::PhaseRecipes`]: `{ id, phases: [{ verb, capability }], preconditions,
//!   postconditions }` procedures. Minecraft's `farming.json` has this shape.
//! - [`ActivityShape::BuildSpecs`]: [`crate::universal_goal::BuildSpec`] goals, whose phases
//!   flatten into steps and whose phase and acceptance predicates become postconditions.
//!   Every pack's `build-specs.json` has this shape; a spec failing `BuildSpec::validate` is
//!   refused.
//! - [`ActivityShape::Intents`]: `{ intent_id, verb, capability }` one-step intents, as in
//!   Minecraft's and Dodge's `intents.json`.
//!
//! All decode to [`ActivityRecord`]. Its steps name manifest capabilities, its limits become
//! the card's numeric fill-ins ([`ActivityRecord::limit_params`]), and its conditions stay
//! text until they are written as tag paths (`docs/PACK_SKELETON_MAP.md` section 5 item 8).
//!
//! Fails closed: duplicate ids, non-finite or negative limits, a missing records array and
//! more than [`MAX_ACTIVITIES`] records are errors. [`ActivityStore::unbound_steps`] lists
//! every step whose capability the manifest does not declare, and the pack check refuses
//! them, so an activity can never ask for a press that does not exist.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::adapter_manifest::AdapterManifest;
use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::knowledge_tables::{id_segment, is_pack_file_name};
use crate::maelstrom_vm::{ActivityKernelKind, ActivitySpec, WrapperConfig};
use crate::mimicry::BindingStatus;
use crate::universal_goal::{BuildSpec, CapabilityVerb};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.lexicon.activities",
        inputs: &["activity-mounts", "pack-activity-files", "adapter-manifest"],
        outputs: &["activity-records", "unbound-steps"],
        subscribes: &[DataTopic::Knowledge],
        publishes: &[DataTopic::Knowledge],
    }],
    calls: &["core.vm.command-sink"],
};

/// Root of the activities slot.
pub const ACTIVITIES_ROOT: &str = "/activities";
/// Activities one pack may declare. W101 declares 17 and Minecraft 2; the bound keeps a
/// malformed file from growing the store without limit.
pub const MAX_ACTIVITIES: usize = 256;

/// Record shape of an activity source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityShape {
    /// [`ActivitySpec`] records: a kernel with wrapper fill-ins and limits.
    KernelSpecs,
    /// Phase procedures: ordered `{ verb, capability }` steps with text conditions.
    PhaseRecipes,
    /// [`BuildSpec`] goals: phased capability steps with acceptance predicates.
    BuildSpecs,
    /// One-step intents: `{ intent_id, verb, capability }`.
    Intents,
}

/// One pack activity file mounted under `/activities`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityMountSpec {
    /// Game-local mount identifier.
    pub mount_id: String,
    /// Pack file name, read from the pack's own directory.
    pub source: String,
    /// JSON pointer to the records array.
    pub records: String,
    /// Record shape.
    pub shape: ActivityShape,
    /// Qualification trust status of the mapping.
    pub status: BindingStatus,
}

impl ActivityMountSpec {
    /// Checks the mount's names; the file is checked by [`decode_activities`].
    pub fn validate(&self) -> Result<(), String> {
        if self.mount_id.trim().is_empty() {
            return Err("activity mount needs a mount_id".into());
        }
        if !is_pack_file_name(&self.source) {
            return Err(format!(
                "activity mount '{}' source '{}' must be a pack file name",
                self.mount_id, self.source
            ));
        }
        // "" is the JSON pointer to the whole document, for files that are a bare array.
        if !(self.records.is_empty() || self.records.starts_with('/')) {
            return Err(format!(
                "activity mount '{}' records must be a JSON pointer",
                self.mount_id
            ));
        }
        Ok(())
    }
}

/// One step of an activity: the verb it serves and the manifest capability it uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityStep {
    /// Universal verb.
    pub verb: CapabilityVerb,
    /// `requires_functions`, `skeleton_slots` or `provides_data` key.
    pub capability: String,
}

/// Limits a card executor enforces for an activity. `None` means the activity sets none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ActivityLimits {
    /// Resource units one run costs (energy, mana).
    pub min_resource_cost: Option<f64>,
    /// Minimum time between actions.
    pub action_interval_ms: Option<f64>,
    /// Watchdog for one run.
    pub timeout_ms: Option<f64>,
    /// Failures in a row before the activity backs off.
    pub max_consecutive_failures: Option<f64>,
    /// Back-off after those failures.
    pub cooldown_ms: Option<f64>,
}

/// One decoded activity at `/activities/<id>`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActivityRecord {
    /// The pack's activity id.
    pub id: String,
    /// `/activities/<id segment>`.
    pub path: String,
    /// Display name, when the pack gives one.
    pub display_name: Option<String>,
    /// Shared mechanical kernel, for kernel activities.
    pub kernel: Option<ActivityKernelKind>,
    /// Wrapper fill-ins (enter, select, early exit, dismiss), for kernel activities.
    pub wrapper: Option<WrapperConfig>,
    /// Ordered steps, for phase procedures.
    pub steps: Vec<ActivityStep>,
    /// Limits.
    pub limits: ActivityLimits,
    /// Conditions before a run, as text until they become tag paths.
    pub preconditions: Vec<String>,
    /// Conditions a run must leave, as text until they become tag paths.
    pub postconditions: Vec<String>,
    /// Mount that declared it.
    pub mount_id: String,
}

impl ActivityRecord {
    /// The limits as named numeric card fill-ins (`limit.cooldown_ms`, ...). Unset limits
    /// are absent, so a rung that needs one withholds the card instead of inventing it.
    #[must_use]
    pub fn limit_params(&self) -> BTreeMap<String, f64> {
        let l = &self.limits;
        [
            ("limit.min_resource_cost", l.min_resource_cost),
            ("limit.action_interval_ms", l.action_interval_ms),
            ("limit.timeout_ms", l.timeout_ms),
            ("limit.max_consecutive_failures", l.max_consecutive_failures),
            ("limit.cooldown_ms", l.cooldown_ms),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (String::from(k), v)))
        .collect()
    }
}

#[derive(Deserialize)]
struct PhaseRecipe {
    id: String,
    phases: Vec<ActivityStep>,
    #[serde(default)]
    preconditions: Vec<String>,
    #[serde(default)]
    postconditions: Vec<String>,
}

/// A one-step intent (`intents.json`).
#[derive(Deserialize)]
struct Intent {
    intent_id: String,
    verb: CapabilityVerb,
    capability: String,
}

fn from_intent(i: Intent, mount_id: &str) -> ActivityRecord {
    ActivityRecord {
        path: format!("{ACTIVITIES_ROOT}/{}", id_segment(&i.intent_id)),
        display_name: None,
        kernel: None,
        wrapper: None,
        steps: alloc::vec![ActivityStep {
            verb: i.verb,
            capability: i.capability,
        }],
        limits: ActivityLimits::default(),
        preconditions: Vec::new(),
        postconditions: Vec::new(),
        id: i.intent_id,
        mount_id: mount_id.into(),
    }
}

fn from_build_spec(s: BuildSpec, mount_id: &str) -> Result<ActivityRecord, String> {
    let report = s.validate(&[]);
    if !report.ok {
        return Err(format!(
            "activity mount '{mount_id}': build spec '{}': {}",
            s.spec_id,
            report.errors.join("; ")
        ));
    }
    let mut steps = Vec::new();
    let mut postconditions = Vec::new();
    for phase in s.phases {
        steps.extend(phase.steps.into_iter().map(|st| ActivityStep {
            verb: st.verb,
            capability: st.adapter_capability_id,
        }));
        postconditions.extend(phase.postconditions);
    }
    postconditions.extend(s.acceptance_predicates);
    Ok(ActivityRecord {
        path: format!("{ACTIVITIES_ROOT}/{}", id_segment(&s.spec_id)),
        display_name: Some(s.title),
        kernel: None,
        wrapper: None,
        steps,
        limits: ActivityLimits::default(),
        preconditions: Vec::new(),
        postconditions,
        id: s.spec_id,
        mount_id: mount_id.into(),
    })
}

fn from_kernel_spec(spec: ActivitySpec, mount_id: &str) -> ActivityRecord {
    ActivityRecord {
        path: format!("{ACTIVITIES_ROOT}/{}", id_segment(&spec.id)),
        display_name: Some(spec.display_name),
        kernel: Some(spec.kernel),
        steps: Vec::new(),
        limits: ActivityLimits {
            min_resource_cost: Some(f64::from(spec.min_resource_cost)),
            action_interval_ms: Some(spec.action_interval_ms),
            timeout_ms: spec.wrapper.timeout_ms,
            max_consecutive_failures: Some(f64::from(spec.max_consecutive_failures)),
            cooldown_ms: Some(spec.cooldown_ms),
        },
        wrapper: Some(spec.wrapper),
        preconditions: Vec::new(),
        postconditions: Vec::new(),
        id: spec.id,
        mount_id: mount_id.into(),
    }
}

fn from_phase_recipe(r: PhaseRecipe, mount_id: &str) -> ActivityRecord {
    ActivityRecord {
        path: format!("{ACTIVITIES_ROOT}/{}", id_segment(&r.id)),
        display_name: None,
        kernel: None,
        wrapper: None,
        steps: r.phases,
        limits: ActivityLimits::default(),
        preconditions: r.preconditions,
        postconditions: r.postconditions,
        id: r.id,
        mount_id: mount_id.into(),
    }
}

/// Decodes `spec`'s activities from the parsed source file `doc`.
pub fn decode_activities(
    spec: &ActivityMountSpec,
    doc: &Value,
) -> Result<Vec<ActivityRecord>, String> {
    spec.validate()?;
    let m = &spec.mount_id;
    let rows = doc
        .pointer(&spec.records)
        .and_then(Value::as_array)
        .ok_or_else(|| {
            format!(
                "activity mount '{m}': {} has no array at '{}'",
                spec.source, spec.records
            )
        })?;
    if rows.len() > MAX_ACTIVITIES {
        return Err(format!("activity mount '{m}': {} records", rows.len()));
    }
    let mut out = Vec::with_capacity(rows.len());
    for (at, row) in rows.iter().enumerate() {
        let bad = |e: serde_json::Error| format!("activity mount '{m}': record {at}: {e}");
        let record = match spec.shape {
            ActivityShape::KernelSpecs => {
                from_kernel_spec(ActivitySpec::deserialize(row).map_err(bad)?, m)
            }
            ActivityShape::PhaseRecipes => {
                from_phase_recipe(PhaseRecipe::deserialize(row).map_err(bad)?, m)
            }
            ActivityShape::BuildSpecs => {
                from_build_spec(BuildSpec::deserialize(row).map_err(bad)?, m)?
            }
            ActivityShape::Intents => from_intent(Intent::deserialize(row).map_err(bad)?, m),
        };
        if record.id.trim().is_empty() {
            return Err(format!("activity mount '{m}': record {at} has no id"));
        }
        if record.kernel.is_none() && record.steps.is_empty() {
            return Err(format!(
                "activity mount '{m}': '{}' has no steps",
                record.id
            ));
        }
        for (name, v) in record.limit_params() {
            if !v.is_finite() || v < 0.0 {
                return Err(format!(
                    "activity mount '{m}': '{}' {name} is {v}",
                    record.id
                ));
            }
        }
        out.push(record);
    }
    Ok(out)
}

/// A pack's activities, by path. Read-only once loaded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActivityStore {
    records: BTreeMap<String, ActivityRecord>,
}

impl ActivityStore {
    /// Decodes and adds `spec`'s activities. Errors on a path already loaded or the cap.
    pub fn load(&mut self, spec: &ActivityMountSpec, doc: &Value) -> Result<usize, String> {
        let decoded = decode_activities(spec, doc)?;
        if self.records.len() + decoded.len() > MAX_ACTIVITIES {
            return Err(format!(
                "activity cap ({MAX_ACTIVITIES}) exceeded by '{}'",
                spec.mount_id
            ));
        }
        let mut fresh = BTreeMap::new();
        for r in decoded {
            if self.records.contains_key(&r.path) || fresh.contains_key(&r.path) {
                return Err(format!(
                    "activity mount '{}': '{}' is declared twice",
                    spec.mount_id, r.path
                ));
            }
            fresh.insert(r.path.clone(), r);
        }
        let n = fresh.len();
        self.records.extend(fresh);
        Ok(n)
    }

    /// Activities loaded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether nothing is loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// One activity by path (`/activities/<id segment>`).
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&ActivityRecord> {
        self.records.get(path)
    }

    /// All activities in path order.
    pub fn iter(&self) -> impl Iterator<Item = &ActivityRecord> {
        self.records.values()
    }

    /// `(activity id, capability)` for every step whose capability the manifest declares
    /// nowhere (`requires_functions`, `skeleton_slots`, `provides_data`).
    #[must_use]
    pub fn unbound_steps(&self, manifest: &AdapterManifest) -> Vec<(String, String)> {
        self.records
            .values()
            .flat_map(|r| r.steps.iter().map(move |s| (r, s)))
            .filter(|(_, s)| {
                !manifest.requires_functions.contains_key(&s.capability)
                    && !manifest.skeleton_slots.contains_key(&s.capability)
                    && !manifest.provides_data.contains_key(&s.capability)
            })
            .map(|(r, s)| (r.id.clone(), s.capability.clone()))
            .collect()
    }
}
