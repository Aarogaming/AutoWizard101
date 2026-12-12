#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `skeleton_coverage`: checks that every artifact a game pack declares reaches the skeleton,
//! and proposes the missing mounts from what other packs already mapped.
//!
//! A pack declares six kinds of artifact (the sixth, calibrated screen regions in
//! `hud-calib.json`, must each reach a `roi_ref`): sensors (`manifest.json` `provides_data`), controls
//! (`requires_functions` plus `control_binding` skeleton slots), memory bindings and memory
//! collections (`memory-bindings.json`), and its other data files, which a `knowledge_mounts`
//! entry mounts under `/knowledge/...` (`crate::knowledge_tables`). Files get no proposal. Each must end up mounted on the pack's
//! [`GameLexiconPack`] skeleton or be listed in its `deferred_mounts` with a reason. An artifact
//! that is neither is a silent gap: the loop can never read or press it.
//!
//! [`audit`] finds the gaps, and for each one tries to propose a mount, in this order:
//! 1. **Donor packs.** Another pack mounts an artifact with the same id (sensor key, control
//!    name, binding key, collection key). Its label, widget and verb carry over; its skeleton
//!    path is kept only if this pack's skeleton has it.
//! 2. **Control names.** A control's CamelCase words that contain every word of one frozen
//!    `act.*` label's leaf (`MoveBackward` -> `act.navigate.backward`) pick that label, if
//!    exactly one label matches.
//!
//! The target path of a control always comes from this pack first (its own mount with the same
//! verb), then from the donor. Proposals are `Candidate` and are never applied silently:
//! [`apply`] adds them to a pack in memory, and a reviewer commits the result. A gap with no
//! proposal stays open until someone mounts or defers it. So every new adapter inherits what
//! the earlier ones taught, and the data, not this module, holds the game knowledge.
//!
//! Fails closed: a `deferred_mounts` entry for an artifact that is mounted, or that the pack
//! does not declare, is an error, so the list cannot go stale.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::Serialize;

use crate::adapter_manifest::{AdapterManifest, ReversibilityTier, SensorBinding};
use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::logical_contract::LogicalKey;
use crate::memory_plane::MemoryPlaneProfile;
use crate::mimicry::BindingStatus;
use crate::native_lexicon::{
    ArchetypeChildBlueprint, CollectionMountSpec, GameLexiconPack, NativeLabel, NativeNamespace,
    ProcessBackendMountSpec, ProcessChannelKind, ShadowEcsWorld, SurfaceActionMountSpec,
    SurfaceUiMountSpec, FROZEN_NATIVE_LEXICON,
};
use crate::ontology::ProvenanceOrigin;
use crate::universal_goal::CapabilityVerb;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.lexicon.skeleton-coverage",
        inputs: &[
            "lexicon-pack",
            "adapter-manifest",
            "memory-profile",
            "donor-packs",
        ],
        outputs: &["coverage-report", "candidate-mounts"],
        subscribes: &[DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &["core.lexicon.shadow-ecs"],
};

/// `skeleton_slots` kind that names a pressable control (other kinds are planner intents).
const CONTROL_SLOT_KIND: &str = "control_binding";
/// Pack files the skeleton is built from rather than mounted on: never audited as artifacts.
/// `names.json` binds universal names to records other mounts load (`crate::universal_name`).
pub const SKELETON_INPUT_FILES: &[&str] = &[
    "manifest.json",
    "lexicon.json",
    "memory-bindings.json",
    "names.json",
];
/// Pack metadata about the pack itself, not game data: `pack-tables.json` only lists which
/// files the `.mpck` digest covers (`maelstrom_platform::mpck_tools`). Never audited.
pub const PACK_META_FILES: &[&str] = &["pack-tables.json"];

/// Kind of pack artifact a gap names; the string form is the `deferred_mounts` key prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    /// `manifest.json` `provides_data` sensor.
    Sensor,
    /// `requires_functions` entry or `control_binding` skeleton slot.
    Control,
    /// `memory-bindings.json` `bindings` entry.
    Memory,
    /// `memory-bindings.json` `collections` entry.
    Collection,
    /// A pack data file (`crafting.json`), mounted by a `knowledge_mounts` entry.
    File,
    /// A calibrated screen region in `hud-calib.json` (`section.key`), mounted by a
    /// `ui_mount` or archetype `roi_ref`.
    Roi,
}

impl ArtifactKind {
    /// The `deferred_mounts` key prefix for this kind.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Sensor => "sensor",
            Self::Control => "control",
            Self::Memory => "memory",
            Self::Collection => "collection",
            Self::File => "file",
            Self::Roi => "roi",
        }
    }
}

/// A mount proposed for a gap, in the exact shape `lexicon.json` takes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "plane", rename_all = "snake_case")]
pub enum MountProposal {
    /// Goes into `maelstrom_surface.ui_mounts`.
    Ui(SurfaceUiMountSpec),
    /// Goes into `maelstrom_surface.action_mounts`.
    Action(SurfaceActionMountSpec),
    /// Goes into `marionette_process.backend_mounts`.
    Backend(ProcessBackendMountSpec),
    /// Goes into `marionette_process.collection_mounts`.
    Collection(CollectionMountSpec),
}

/// One declared artifact with no skeleton mount.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoverageGap {
    /// Artifact kind.
    pub kind: ArtifactKind,
    /// Artifact id (sensor key, control name, binding or collection key).
    pub id: String,
    /// The pack's recorded reason, when the gap is deferred on purpose.
    pub deferred: Option<String>,
    /// The proposed mount, when a donor or a name rule found one.
    pub proposal: Option<MountProposal>,
    /// Where the proposal came from (`donor:<workspace>` or `name:<act label>`).
    pub rule: Option<String>,
}

impl CoverageGap {
    /// The `deferred_mounts` key for this gap.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind.prefix(), self.id)
    }
}

/// Coverage of one pack's declared artifacts by its skeleton.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoverageReport {
    /// Audited workspace.
    pub workspace_id: String,
    /// Declared artifacts.
    pub artifacts: usize,
    /// Artifacts with a mount.
    pub mounted: usize,
    /// Artifacts without one, deferred or open.
    pub gaps: Vec<CoverageGap>,
}

impl CoverageReport {
    /// Gaps that are neither mounted nor deferred: what a pack check fails on.
    pub fn open(&self) -> impl Iterator<Item = &CoverageGap> {
        self.gaps.iter().filter(|g| g.deferred.is_none())
    }
}

/// What a pack directory holds besides its manifest and memory profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackListing {
    /// Top-level file names.
    pub files: Vec<String>,
    /// Calibrated screen regions, `section.key`, from `hud-calib.json`.
    pub rois: Vec<String>,
}

impl PackListing {
    /// A listing from the directory's file names and its parsed `hud-calib.json`, if any.
    /// Every object section's keys whose value is a region (an object) or a region list (an
    /// array) are regions; scalar entries (`schemaVersion`, `gameId`) are not.
    #[must_use]
    pub fn new(files: Vec<String>, hud_calib: Option<&serde_json::Value>) -> Self {
        let mut rois = Vec::new();
        if let Some(sections) = hud_calib.and_then(serde_json::Value::as_object) {
            for (section, keys) in sections {
                let Some(keys) = keys.as_object() else {
                    continue;
                };
                for (key, region) in keys {
                    if region.is_object() || region.is_array() {
                        rois.push(format!("{section}.{key}"));
                    }
                }
            }
        }
        Self { files, rois }
    }
}

/// Every artifact the manifest, memory profile and pack files declare, by kind and id.
/// `listing` gives the pack directory's files and calibrated regions.
#[must_use]
pub fn declared_artifacts(
    manifest: &AdapterManifest,
    profile: Option<&MemoryPlaneProfile>,
    listing: &PackListing,
) -> BTreeSet<(ArtifactKind, String)> {
    let mut out = BTreeSet::new();
    for key in manifest.provides_data.keys() {
        out.insert((ArtifactKind::Sensor, key.clone()));
    }
    for key in manifest.requires_functions.keys() {
        out.insert((ArtifactKind::Control, key.clone()));
    }
    for (key, slot) in &manifest.skeleton_slots {
        if slot.slot_kind == CONTROL_SLOT_KIND {
            out.insert((ArtifactKind::Control, key.clone()));
        }
    }
    if let Some(profile) = profile {
        for key in profile.bindings.keys() {
            out.insert((ArtifactKind::Memory, key.as_str().to_string()));
        }
        for key in profile.collections.keys() {
            out.insert((ArtifactKind::Collection, key.as_str().to_string()));
        }
    }
    for roi in &listing.rois {
        out.insert((ArtifactKind::Roi, roi.clone()));
    }
    for file in &listing.files {
        if file.ends_with(".json")
            && !SKELETON_INPUT_FILES.contains(&file.as_str())
            && !PACK_META_FILES.contains(&file.as_str())
        {
            out.insert((ArtifactKind::File, file.clone()));
        }
    }
    out
}

fn is_mounted(pack: &GameLexiconPack, kind: ArtifactKind, id: &str) -> bool {
    match kind {
        ArtifactKind::Sensor => pack
            .maelstrom_surface
            .ui_mounts
            .iter()
            .any(|m| m.sensor_ref.as_deref() == Some(id)),
        ArtifactKind::Control => pack
            .maelstrom_surface
            .action_mounts
            .iter()
            .any(|m| m.binding_ref == id),
        ArtifactKind::Memory => pack.marionette_process.backend_mounts.iter().any(|m| {
            matches!(&m.channel, ProcessChannelKind::MemoryBinding { binding_key } if binding_key == id)
        }),
        ArtifactKind::Collection => pack
            .marionette_process
            .collection_mounts
            .iter()
            .any(|m| m.collection_key.as_str() == id),
        ArtifactKind::File => {
            pack.knowledge_mounts.iter().any(|m| m.source == id)
                || pack.activity_mounts.iter().any(|m| m.source == id)
                || pack.policy_mounts.iter().any(|m| m.source == id)
                || pack.condition_mounts.iter().any(|m| m.source == id)
        }
        ArtifactKind::Roi => {
            pack.maelstrom_surface
                .ui_mounts
                .iter()
                .any(|m| m.roi_ref.as_deref() == Some(id))
                || pack.archetypes.values().any(|a| {
                    let mut stack: Vec<&ArchetypeChildBlueprint> = a.children.iter().collect();
                    while let Some(c) = stack.pop() {
                        if c.roi_ref.as_deref() == Some(id) {
                            return true;
                        }
                        stack.extend(c.children.iter());
                    }
                    false
                })
        }
    }
}

/// Audits `pack` against what its manifest and memory profile declare, proposing mounts from
/// `donors` (other packs; the pack itself is skipped if passed). Errors on a stale
/// `deferred_mounts` entry or a skeleton the pack cannot build.
pub fn audit(
    pack: &GameLexiconPack,
    manifest: &AdapterManifest,
    profile: Option<&MemoryPlaneProfile>,
    listing: &PackListing,
    donors: &[&GameLexiconPack],
) -> Result<CoverageReport, String> {
    let world = ShadowEcsWorld::from_pack(pack)?;
    let donors: Vec<&GameLexiconPack> = donors
        .iter()
        .copied()
        .filter(|d| d.workspace_id != pack.workspace_id)
        .collect();
    let declared = declared_artifacts(manifest, profile, listing);
    let declared_keys: BTreeSet<String> = declared
        .iter()
        .map(|(k, id)| format!("{}:{id}", k.prefix()))
        .collect();
    for k in &pack.knowledge_mounts {
        if !listing.files.contains(&k.source) {
            return Err(format!(
                "{}: knowledge mount '{}' reads '{}', which the pack does not have",
                pack.workspace_id, k.mount_id, k.source
            ));
        }
    }
    for a in &pack.activity_mounts {
        if !listing.files.contains(&a.source) {
            return Err(format!(
                "{}: activity mount '{}' reads '{}', which the pack does not have",
                pack.workspace_id, a.mount_id, a.source
            ));
        }
    }
    for p in &pack.policy_mounts {
        if !listing.files.contains(&p.source) {
            return Err(format!(
                "{}: policy mount '{}' reads '{}', which the pack does not have",
                pack.workspace_id, p.mount_id, p.source
            ));
        }
    }
    for c in &pack.condition_mounts {
        if !listing.files.contains(&c.source) {
            return Err(format!(
                "{}: condition mount '{}' reads '{}', which the pack does not have",
                pack.workspace_id, c.mount_id, c.source
            ));
        }
    }
    for key in pack.deferred_mounts.keys() {
        if !declared_keys.contains(key) {
            return Err(format!(
                "{}: deferred_mounts '{key}' names nothing the pack declares",
                pack.workspace_id
            ));
        }
    }

    let mut report = CoverageReport {
        workspace_id: pack.workspace_id.clone(),
        artifacts: declared.len(),
        mounted: 0,
        gaps: Vec::new(),
    };
    for (kind, id) in declared {
        let key = format!("{}:{id}", kind.prefix());
        if is_mounted(pack, kind, &id) {
            if pack.deferred_mounts.contains_key(&key) {
                return Err(format!(
                    "{}: deferred_mounts '{key}' is mounted; remove the entry",
                    pack.workspace_id
                ));
            }
            report.mounted += 1;
            continue;
        }
        let found = match kind {
            ArtifactKind::Sensor => propose_sensor(pack, manifest, &world, &donors, &id),
            ArtifactKind::Control => propose_control(pack, &world, &donors, &id),
            ArtifactKind::Memory => propose_memory(pack, &world, &donors, &id),
            ArtifactKind::Collection => propose_collection(pack, profile, &world, &donors, &id),
            // A file's record shape is the game's own: someone writes its knowledge mount.
            ArtifactKind::File => None,
            ArtifactKind::Roi => None,
        };
        let (proposal, rule) = match found {
            Some((p, r)) => (Some(p), Some(r)),
            None => (None, None),
        };
        report.gaps.push(CoverageGap {
            kind,
            deferred: pack.deferred_mounts.get(&key).cloned(),
            id,
            proposal,
            rule,
        });
    }
    Ok(report)
}

fn has_path(world: &ShadowEcsWorld, path: &str) -> bool {
    world.entity_by_path(path).is_some()
}

fn auto_mount_id(pack: &GameLexiconPack, kind: ArtifactKind, id: &str) -> String {
    format!("{}.auto.{}.{id}", pack.workspace_id, kind.prefix())
}

fn propose_sensor(
    pack: &GameLexiconPack,
    manifest: &AdapterManifest,
    world: &ShadowEcsWorld,
    donors: &[&GameLexiconPack],
    id: &str,
) -> Option<(MountProposal, String)> {
    let donor = donors.iter().find_map(|d| {
        d.maelstrom_surface
            .ui_mounts
            .iter()
            .find(|m| m.sensor_ref.as_deref() == Some(id) && has_path(world, &m.skeleton_path))
            .map(|m| (m, d.workspace_id.as_str()))
    })?;
    let roi_ref = match manifest.provides_data.get(id)? {
        SensorBinding::OcrRegion { roi_key, .. } | SensorBinding::BarGauge { roi_key, .. } => {
            Some(roi_key.clone())
        }
        _ => None,
    };
    let (m, ws) = donor;
    Some((
        MountProposal::Ui(SurfaceUiMountSpec {
            mount_id: auto_mount_id(pack, ArtifactKind::Sensor, id),
            skeleton_path: m.skeleton_path.clone(),
            widget_kind: m.widget_kind,
            roi_ref,
            sensor_ref: Some(id.to_string()),
            obs_label: m.obs_label,
            extra_components: Vec::new(),
            keep_out: false,
        }),
        format!("donor:{ws}"),
    ))
}

/// Lowercase words of a CamelCase or snake_case name.
fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in name.chars() {
        if ch == '_' || ch == '.' || ch == '-' {
            if !cur.is_empty() {
                out.push(core::mem::take(&mut cur));
            }
        } else if ch.is_ascii_uppercase() && !cur.is_empty() {
            out.push(core::mem::take(&mut cur));
            cur.push(ch.to_ascii_lowercase());
        } else {
            cur.push(ch.to_ascii_lowercase());
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The one frozen `act.*` label whose leaf words all appear in `control`, if exactly one.
fn act_label_by_name(control: &str) -> Option<NativeLabel> {
    let have = words(control);
    let mut hits = FROZEN_NATIVE_LEXICON
        .iter()
        .filter(|(_, ns)| *ns == NativeNamespace::Act)
        .filter(|(raw, _)| {
            let leaf = raw.rsplit('.').next().unwrap_or(raw);
            words(leaf).iter().all(|w| have.contains(w))
        });
    let first = hits.next()?;
    if hits.next().is_some() {
        return None;
    }
    NativeLabel::parse(first.0).ok()
}

fn propose_control(
    pack: &GameLexiconPack,
    world: &ShadowEcsWorld,
    donors: &[&GameLexiconPack],
    id: &str,
) -> Option<(MountProposal, String)> {
    // Prefer a donor whose target path this skeleton has (a 3D pack learns `MoveLeft` from
    // another 3D pack, not from a 2D arena), else any donor for its verb and label.
    let mut candidates = donors.iter().flat_map(|d| {
        d.maelstrom_surface
            .action_mounts
            .iter()
            .filter(|m| m.binding_ref == id)
            .map(|m| (m, d.workspace_id.as_str()))
    });
    let first = candidates.next();
    let donor = first
        .into_iter()
        .chain(candidates)
        .find(|(m, _)| has_path(world, &m.target_skeleton_path))
        .or(first);
    let (verb, act_label, donor_path, rule) = match donor {
        Some((m, ws)) => (
            m.verb,
            m.act_label,
            Some(m.target_skeleton_path.clone()),
            format!("donor:{ws}"),
        ),
        None => {
            let label = act_label_by_name(id)?;
            // The verb an act label carries, as any pack (this one included) already uses it,
            // else the verb its frozen group names.
            let verb = core::iter::once(pack)
                .chain(donors.iter().copied())
                .flat_map(|d| d.maelstrom_surface.action_mounts.iter())
                .find(|m| m.act_label == label)
                .map(|m| m.verb)
                .or_else(|| verb_of_act_group(label))?;
            (verb, label, None, format!("name:{}", label.as_str()))
        }
    };
    let target =
        own_target(pack, verb, world).or_else(|| donor_path.filter(|p| has_path(world, p)))?;
    Some((
        MountProposal::Action(SurfaceActionMountSpec {
            binding_ref: id.to_string(),
            verb,
            act_label,
            target_skeleton_path: target,
            status: BindingStatus::Candidate,
            provenance: ProvenanceOrigin::ManualSeed,
            reversibility: ReversibilityTier::default(),
        }),
        rule,
    ))
}

/// The verb a frozen `act.<group>.*` label's group names (`act.navigate.backward` ->
/// `Navigate`). Only used when no pack has mounted the label yet.
fn verb_of_act_group(label: NativeLabel) -> Option<CapabilityVerb> {
    match label.as_str().split('.').nth(1)? {
        "navigate" => Some(CapabilityVerb::Navigate),
        "manipulate" => Some(CapabilityVerb::Manipulate),
        "communicate" => Some(CapabilityVerb::Communicate),
        "secure" => Some(CapabilityVerb::Secure),
        _ => None,
    }
}

/// Where this pack's own mounts with `verb` already point.
fn own_target(
    pack: &GameLexiconPack,
    verb: CapabilityVerb,
    world: &ShadowEcsWorld,
) -> Option<String> {
    pack.maelstrom_surface
        .action_mounts
        .iter()
        .find(|m| m.verb == verb && has_path(world, &m.target_skeleton_path))
        .map(|m| m.target_skeleton_path.clone())
}

fn propose_memory(
    pack: &GameLexiconPack,
    world: &ShadowEcsWorld,
    donors: &[&GameLexiconPack],
    id: &str,
) -> Option<(MountProposal, String)> {
    let (m, ws) = donors.iter().find_map(|d| {
        d.marionette_process
            .backend_mounts
            .iter()
            .find(|m| {
                matches!(&m.channel, ProcessChannelKind::MemoryBinding { binding_key } if binding_key == id)
                    && has_path(world, &m.skeleton_path)
            })
            .map(|m| (m, d.workspace_id.as_str()))
    })?;
    Some((
        MountProposal::Backend(ProcessBackendMountSpec {
            mount_id: auto_mount_id(pack, ArtifactKind::Memory, id),
            skeleton_path: m.skeleton_path.clone(),
            channel: ProcessChannelKind::MemoryBinding {
                binding_key: id.to_string(),
            },
            observation_key: LogicalKey::new(id).ok()?,
            backend_label: m.backend_label,
            agreement_tolerance: None,
            status: BindingStatus::Candidate,
            provenance: ProvenanceOrigin::ManualSeed,
        }),
        format!("donor:{ws}"),
    ))
}

fn propose_collection(
    pack: &GameLexiconPack,
    profile: Option<&MemoryPlaneProfile>,
    world: &ShadowEcsWorld,
    donors: &[&GameLexiconPack],
    id: &str,
) -> Option<(MountProposal, String)> {
    let key = LogicalKey::new(id).ok()?;
    let fields = &profile?.collections.get(&key)?.fields;
    let (m, ws) = donors.iter().find_map(|d| {
        d.marionette_process
            .collection_mounts
            .iter()
            .find(|m| m.collection_key == key && has_path(world, &m.parent_skeleton_path))
            .map(|m| (m, d.workspace_id.as_str()))
    })?;
    let field_labels: BTreeMap<String, NativeLabel> = m
        .field_labels
        .iter()
        .filter(|(name, _)| fields.contains_key(*name))
        .map(|(name, label)| (name.clone(), *label))
        .collect();
    if field_labels.is_empty() {
        return None;
    }
    Some((
        MountProposal::Collection(CollectionMountSpec {
            mount_id: auto_mount_id(pack, ArtifactKind::Collection, id),
            collection_key: key,
            parent_skeleton_path: m.parent_skeleton_path.clone(),
            instance_prefix: m.instance_prefix.clone(),
            field_labels,
            status: BindingStatus::Candidate,
        }),
        format!("donor:{ws}"),
    ))
}

/// Adds every open gap's proposal to `pack` and checks the pack still validates and builds.
/// Returns how many mounts were added. Deferred gaps are left alone.
pub fn apply(pack: &mut GameLexiconPack, report: &CoverageReport) -> Result<usize, String> {
    if report.workspace_id != pack.workspace_id {
        return Err(format!(
            "coverage report is for '{}', not '{}'",
            report.workspace_id, pack.workspace_id
        ));
    }
    let mut added = 0usize;
    for gap in report.open() {
        let Some(proposal) = &gap.proposal else {
            continue;
        };
        match proposal.clone() {
            MountProposal::Ui(m) => pack.maelstrom_surface.ui_mounts.push(m),
            MountProposal::Action(m) => pack.maelstrom_surface.action_mounts.push(m),
            MountProposal::Backend(m) => pack.marionette_process.backend_mounts.push(m),
            MountProposal::Collection(m) => pack.marionette_process.collection_mounts.push(m),
        }
        added += 1;
    }
    pack.validate()?;
    ShadowEcsWorld::from_pack(pack)?;
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_words_pick_one_act_label() {
        assert_eq!(
            act_label_by_name("MoveBackward").map(NativeLabel::as_str),
            Some("act.navigate.backward")
        );
        assert_eq!(
            act_label_by_name("OpenInventory").map(NativeLabel::as_str),
            Some("act.manipulate.open_inventory")
        );
        // No act leaf is all inside these words: no guess.
        assert_eq!(act_label_by_name("CloseScreen"), None);
        assert_eq!(act_label_by_name("MoveLeft"), None);
        assert_eq!(words("vital.health_ratio"), ["vital", "health", "ratio"]);
    }
}
