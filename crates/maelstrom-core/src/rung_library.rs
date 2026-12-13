#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `rung_library`: Maelstrom's game-neutral decision programs (section 7 step 6 of
//! `docs/PACK_SKELETON_MAP.md`). A decision that used to sit in an adapter's Rust ("drink a
//! potion below 25 % health") becomes a [`SkeletonLadderProgram`] here, written only against
//! skeleton tags and `/policy/<domain>` thresholds, and the number moves into the pack.
//!
//! Programs are JSON files under `crates/maelstrom-core/programs/`, embedded at build time so
//! the library ships with the binary. [`program`] parses and validates one; a program
//! with `{name}` placeholders is a template that [`instantiate`] fills from a pack's
//! [`RungProgramUse`] (`retry_lockout` with `domain = silver_chest`), so the library names no
//! game activity;
//! [`unmet_inputs`] says which of a program's input tags a pack cannot supply (a skeleton
//! path the pack's world lacks, or a policy tag it does not mount), so the pack check can
//! report which programs each pack runs.
//!
//! Fails closed: a program that fails [`SkeletonLadderProgram::validate`] is an error, and a
//! program run on a pack with unmet inputs never fires, since an absent tag satisfies no
//! contact (`tag_db::is_vital_tag`).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::ladder_logic::LadderContact;
use crate::native_lexicon::{is_skeleton_tag_name, SKELETON_TAG_SEP};
use crate::policy_tables::POLICY_ROOT;
use crate::skeleton_ladder::{FillIn, SkeletonLadderProgram};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.decide.rung-library",
        inputs: &["skeleton-tags", "policy-tags"],
        outputs: &["skeleton-ladder-programs"],
        subscribes: &[DataTopic::Governance],
        publishes: &[DataTopic::Governance],
    }],
    calls: &["core.plc.skeleton-ladder", "core.lexicon.policy-tables"],
};

/// Every library program: `(program_id, embedded JSON)`.
pub const LIBRARY: &[(&str, &str)] = &[
    (
        "vitals_recovery",
        include_str!("../programs/vitals_recovery.json"),
    ),
    (
        "retry_lockout",
        include_str!("../programs/retry_lockout.json"),
    ),
    (
        "resource_reserve",
        include_str!("../programs/resource_reserve.json"),
    ),
    (
        "resource_cap",
        include_str!("../programs/resource_cap.json"),
    ),
    ("vitals_exit", include_str!("../programs/vitals_exit.json")),
    (
        "vitals_ready",
        include_str!("../programs/vitals_ready.json"),
    ),
    (
        "turn_priority",
        include_str!("../programs/turn_priority.json"),
    ),
    (
        "goal_count_exit",
        include_str!("../programs/goal_count_exit.json"),
    ),
    ("stage_ready", include_str!("../programs/stage_ready.json")),
    ("evade_lane", include_str!("../programs/evade_lane.json")),
];

/// One library program a pack runs (`lexicon.json` `rung_programs`), with its template
/// parameters (`{"domain": "gardening", "pool": "energy"}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RungProgramUse {
    /// Library program id.
    pub program: String,
    /// Template parameter values, each `[a-z0-9_]`.
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

impl RungProgramUse {
    /// The validated program this use names.
    pub fn build(&self) -> Result<SkeletonLadderProgram, String> {
        instantiate(&self.program, &self.params)
    }
}

fn raw(id: &str) -> Result<&'static str, String> {
    LIBRARY
        .iter()
        .find(|(k, _)| *k == id)
        .map(|(_, r)| *r)
        .ok_or_else(|| format!("no library program '{id}'"))
}

/// The `{name}` placeholders in a program's text. JSON's own braces are followed by
/// whitespace or a quote, so only `{` + `[a-z_]+` + `}` counts.
#[must_use]
pub fn placeholders(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        rest = &rest[start + 1..];
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_lowercase() || *b == b'_')
            .count();
        if len > 0 && rest.as_bytes().get(len) == Some(&b'}') {
            out.insert(String::from(&rest[..len]));
        }
    }
    out
}

/// Whether library program `id` takes template parameters.
#[must_use]
pub fn is_template(id: &str) -> bool {
    raw(id).is_ok_and(|r| !placeholders(r).is_empty())
}

/// Parses and validates library program `id` with `params` filled in. Every placeholder needs
/// a value, every value must be used, and values are `[a-z0-9_]`; the program's `program_id`
/// must equal `id`.
pub fn instantiate(
    id: &str,
    params: &BTreeMap<String, String>,
) -> Result<SkeletonLadderProgram, String> {
    let mut text = String::from(raw(id)?);
    let wanted = placeholders(&text);
    for (name, value) in params {
        if !wanted.contains(name) {
            return Err(format!("library program '{id}' has no parameter '{name}'"));
        }
        if value.is_empty()
            || !value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(format!("parameter {name}='{value}' must be [a-z0-9_]"));
        }
        text = text.replace(&format!("{{{name}}}"), value);
    }
    if let Some(missing) = wanted.iter().find(|n| !params.contains_key(*n)) {
        return Err(format!(
            "library program '{id}' needs parameter '{missing}'"
        ));
    }
    let p = SkeletonLadderProgram::from_json(&text)?;
    if p.program_id != id {
        return Err(format!(
            "library program '{id}' declares program_id '{}'",
            p.program_id
        ));
    }
    Ok(p)
}

/// Parses and validates parameterless library program `id`.
pub fn program(id: &str) -> Result<SkeletonLadderProgram, String> {
    instantiate(id, &BTreeMap::new())
}

/// Every skeleton or policy tag the program reads, in contacts and fill-ins.
#[must_use]
pub fn input_tags(p: &SkeletonLadderProgram) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for rung in &p.rungs {
        for c in &rung.contacts {
            let tags: Vec<&String> = match c {
                LadderContact::Xic { tag }
                | LadderContact::Xio { tag }
                | LadderContact::Compare { tag, .. } => alloc::vec![tag],
                LadderContact::CompareTags { tag, other, .. } => alloc::vec![tag, other],
            };
            out.extend(
                tags.into_iter()
                    .filter(|t| is_skeleton_tag_name(t))
                    .cloned(),
            );
        }
    }
    for coil in &p.card_coils {
        for f in coil.fill_ins.values() {
            if let FillIn::Tag { tag } = f {
                if is_skeleton_tag_name(tag) {
                    out.insert(tag.clone());
                }
            }
        }
    }
    out
}

/// The program's input tags a pack cannot supply: a policy tag not in `policy_tags`, or a
/// skeleton tag whose path `has_path` rejects. Empty means the pack can run the program.
#[must_use]
pub fn unmet_inputs(
    p: &SkeletonLadderProgram,
    has_path: impl Fn(&str) -> bool,
    policy_tags: &BTreeSet<String>,
) -> Vec<String> {
    input_tags(p)
        .into_iter()
        .filter(|tag| {
            let path = tag.split(SKELETON_TAG_SEP).next().unwrap_or_default();
            if path == POLICY_ROOT || path.starts_with(&format!("{POLICY_ROOT}/")) {
                !policy_tags.contains(tag)
            } else {
                !has_path(path)
            }
        })
        .collect()
}

/// The program's skeleton input tags (policy tags excluded) that no declared source in `pack`
/// writes: neither a Surface `ui_mount` with a `sensor_ref` and that `obs_label` on that path,
/// nor a Marionette process mount with that `backend_label` on that path. Such an input exists
/// in the skeleton but stays absent at run time, so its contacts never close. A readiness
/// report, not a pass/fail check: a pack may declare a program before its sensor exists.
#[must_use]
pub fn unfed_inputs(
    p: &SkeletonLadderProgram,
    pack: &crate::native_lexicon::GameLexiconPack,
) -> Vec<String> {
    input_tags(p)
        .into_iter()
        .filter(|tag| {
            let mut parts = tag.splitn(2, SKELETON_TAG_SEP);
            let path = parts.next().unwrap_or_default();
            let label = parts.next().unwrap_or_default();
            if path == POLICY_ROOT || path.starts_with(&format!("{POLICY_ROOT}/")) {
                return false;
            }
            // A text or vector reading adds a suffix (`.present`, `.x`) to its label.
            let names =
                |l: &str| label == l || label.strip_prefix(l).is_some_and(|s| s.starts_with('.'));
            let surface = pack.maelstrom_surface.ui_mounts.iter().any(|m| {
                m.skeleton_path == path
                    && m.sensor_ref.is_some()
                    && m.obs_label.is_some_and(|l| names(l.as_str()))
            });
            let process = pack
                .marionette_process
                .backend_mounts
                .iter()
                .any(|m| m.skeleton_path == path && names(m.backend_label.as_str()));
            !surface && !process
        })
        .collect()
}
