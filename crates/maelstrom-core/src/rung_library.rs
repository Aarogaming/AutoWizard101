#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `rung_library`: Maelstrom's game-neutral decision programs (section 7 step 6 of
//! `docs/PACK_SKELETON_MAP.md`). A decision that used to sit in an adapter's Rust ("drink a
//! potion below 25 % health") becomes a [`SkeletonLadderProgram`] here, written only against
//! skeleton tags and `/policy/<domain>` thresholds, and the number moves into the pack.
//!
//! Programs are JSON files under `crates/maelstrom-core/programs/`, embedded at build time so
//! the library ships with the binary. [`program`] parses and validates one;
//! [`unmet_inputs`] says which of a program's input tags a pack cannot supply (a skeleton
//! path the pack's world lacks, or a policy tag it does not mount), so the pack check can
//! report which programs each pack runs.
//!
//! Fails closed: a program that fails [`SkeletonLadderProgram::validate`] is an error, and a
//! program run on a pack with unmet inputs never fires, since an absent tag satisfies no
//! contact (`tag_db::is_vital_tag`).

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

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
pub const LIBRARY: &[(&str, &str)] = &[(
    "vitals_recovery",
    include_str!("../programs/vitals_recovery.json"),
)];

/// Parses and validates library program `id`; its `program_id` must equal `id`.
pub fn program(id: &str) -> Result<SkeletonLadderProgram, String> {
    let (_, raw) = LIBRARY
        .iter()
        .find(|(k, _)| *k == id)
        .ok_or_else(|| format!("no library program '{id}'"))?;
    let p = SkeletonLadderProgram::from_json(raw)?;
    if p.program_id != id {
        return Err(format!(
            "library program '{id}' declares program_id '{}'",
            p.program_id
        ));
    }
    Ok(p)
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
