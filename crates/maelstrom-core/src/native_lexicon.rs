#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `native_lexicon`: Frozen 6-namespace native lexicon, preset branching `ShadowEcsWorld`
//! game/UI skeletons, and dual-plane (`Maelstrom` Surface + `Marionette` Process) adapter
//! bindings (`PROP-NATIVE-LEXICON-01`).
//!
//! # Purpose & Architectural Invariants
//! - **One Frozen Native Lexicon (No Second Ontology):** Unifies [`crate::ontology`] (`reality.*`),
//!   [`crate::ui_transaction`] (`ui.*`), [`crate::adapter_manifest`] (`obs.*`),
//!   [`crate::memory_plane`] (`backend.*`), [`crate::universal_goal`] (`act.*`), and
//!   [`crate::knowledge_index`] (`knowledge.*`) into one validated [`NativeLabel`] type backed by
//!   [`LogicalKey`]. Unknown or misspelled core labels fail closed at parse time.
//! - **Bevy-Inspired Branching Shadow-ECS (`ShadowEcsWorld`):** Models every workspace as a
//!   parent/child entity tree (`/world/...` and `/ui/...`) composed from declarative
//!   [`SkeletonPreset`] bundles. Game-local variants such as `"w101:enemy-variant-924"` or nested
//!   UI subtrees such as Wizard101's `RootWindow/Spellbook` spawn as multi-component
//!   [`ArchetypeBlueprint`] bundles rather than polluting the core vocabulary.
//! - **Dual-Plane Adapter Separation & Reconciliation:** Each game pack declares both a
//!   [`SurfaceAdapterSpec`] (`AttachmentPlane::Surface`) and a [`ProcessAdapterSpec`]
//!   (`AttachmentPlane::Process`) mounting onto shared skeleton paths. Cross-plane disagreement
//!   beyond `agreement_tolerance` transitions a node to [`NodeEpistemicState::NeedsRecheck`] and
//!   vetoes mutating actions on that subtree; `keep_out` UI nodes unconditionally block actuation.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

use crate::adapter_manifest::{AdapterManifest, ReversibilityTier};
use crate::data_service::{CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry};
use crate::external_prior::{ExternalPriorStore, PriorKind, TrustLevel};
use crate::logical_contract::{
    AttachmentPlane, Command, CommandAction, LogicalKey, LogicalValue, Observation,
};
use crate::mimicry::BindingStatus;
use crate::multi_radix_frame::{
    MultiRadixStateFrame, TernaryBitPlane64x64, Trit, GRID_SIDE, RW_PROPOSAL_SLOTS,
};
use crate::ontology::ProvenanceOrigin;
use crate::tag_db::CoreTelemetrySnapshot;
use crate::ui_transaction::{NormalizedScreenState, UiWidgetDescriptor, UiWidgetKind};
use crate::universal_goal::CapabilityVerb;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.lexicon.shadow-ecs",
        inputs: &["lexicon-pack-json", "observations"],
        outputs: &["shadow-world-summary", "telemetry-projection"],
        subscribes: &[DataTopic::Knowledge, DataTopic::Context],
        publishes: &[DataTopic::Context],
    }],
    calls: &[
        "core.contract.logical-blackboard",
        "core.ontology.grammar",
        "core.goals.universal-ir",
        "core.ui.modal-transaction",
        "core.plc.tag-database",
    ],
};

/// Canonical schema version for `games/<slug>/lexicon.json` packs.
pub const LEXICON_PACK_SCHEMA_VERSION: u32 = 1;

/// Maximum JSON byte size (`256 KiB`) accepted by [`GameLexiconPack::from_json`].
pub const MAX_LEXICON_JSON_BYTES: usize = 262_144;

/// Maximum parent-to-leaf nesting depth permitted in [`ShadowEcsWorld`] (`0..=8`).
pub const MAX_TREE_DEPTH: u8 = 8;

/// Maximum concurrent entity count permitted in one [`ShadowEcsWorld`].
pub const MAX_ECS_ENTITIES: usize = 512;

/// Forbidden substrings in [`ProcessAdapterSpec`] channels (`AGENTS.md` read-only Marionette rule).
const FORBIDDEN_PROCESS_CHANNEL_VERBS: &[&str] = &[
    "write",
    "freeze",
    "inject",
    "patch",
    "teleport",
    "spoof",
    "send_packet",
];

/// Canonical namespace partitioning the frozen native lexicon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeNamespace {
    /// Spatial/entity/affordance/hazard/predicate components (`reality.*`).
    Reality,
    /// Hierarchical UI tree layers, widgets, and interaction states (`ui.*`).
    Ui,
    /// Maelstrom `Surface`-plane sensor observations (`obs.*`).
    Obs,
    /// Marionette `Process`-plane read-only memory/UI-tree/save facts (`backend.*`).
    Backend,
    /// Lease-gated intent/action slots mapped to `CapabilityVerb` (`act.*`).
    Act,
    /// Static pack domain properties and entity relationships (`knowledge.*`).
    Knowledge,
}

/// Complete frozen native lexicon (`(canonical_key, NativeNamespace)`).
///
/// Every entry is validated as a [`LogicalKey`] and belongs to exactly one [`NativeNamespace`].
pub const FROZEN_NATIVE_LEXICON: &[(&str, NativeNamespace)] = &[
    // 1. reality.* (26 keys)
    ("reality.manifold.zone", NativeNamespace::Reality),
    ("reality.manifold.arena_2d", NativeNamespace::Reality),
    ("reality.entity.player", NativeNamespace::Reality),
    ("reality.entity.npc", NativeNamespace::Reality),
    ("reality.entity.hostile", NativeNamespace::Reality),
    ("reality.entity.ally", NativeNamespace::Reality),
    ("reality.entity.collectible", NativeNamespace::Reality),
    // Combat disposition beyond `hostile`/`ally` (PROP-ASSET-CODEX-01): attacks only once
    // provoked, never attacks, or neither attacks nor flees (ambient, projectiles, vehicles).
    ("reality.entity.neutral", NativeNamespace::Reality),
    ("reality.entity.passive", NativeNamespace::Reality),
    ("reality.entity.inert", NativeNamespace::Reality),
    ("reality.role.quest_giver", NativeNamespace::Reality),
    ("reality.role.vendor", NativeNamespace::Reality),
    ("reality.tier.mob", NativeNamespace::Reality),
    ("reality.tier.elite", NativeNamespace::Reality),
    ("reality.tier.boss", NativeNamespace::Reality),
    ("reality.affordance.interactable", NativeNamespace::Reality),
    ("reality.affordance.container", NativeNamespace::Reality),
    ("reality.affordance.harvestable", NativeNamespace::Reality),
    ("reality.affordance.craft_station", NativeNamespace::Reality),
    ("reality.connector.portal", NativeNamespace::Reality),
    ("reality.connector.fast_travel", NativeNamespace::Reality),
    ("reality.hazard.aoe", NativeNamespace::Reality),
    ("reality.hazard.projectile", NativeNamespace::Reality),
    ("reality.hazard.melee", NativeNamespace::Reality),
    ("reality.hazard.explosion", NativeNamespace::Reality),
    ("reality.hazard.status_effect", NativeNamespace::Reality),
    ("reality.predicate.in_combat", NativeNamespace::Reality),
    ("reality.predicate.is_loading", NativeNamespace::Reality),
    ("reality.predicate.arrived", NativeNamespace::Reality),
    // 2. ui.* (16 keys)
    ("ui.root.viewport", NativeNamespace::Ui),
    ("ui.layer.hud", NativeNamespace::Ui),
    ("ui.layer.prompts", NativeNamespace::Ui),
    ("ui.layer.modals", NativeNamespace::Ui),
    ("ui.layer.arena", NativeNamespace::Ui),
    ("ui.layer.minigame", NativeNamespace::Ui),
    ("ui.layer.session_select", NativeNamespace::Ui),
    ("ui.widget.bar", NativeNamespace::Ui),
    ("ui.widget.label", NativeNamespace::Ui),
    ("ui.widget.button", NativeNamespace::Ui),
    ("ui.widget.slot", NativeNamespace::Ui),
    ("ui.widget.grid", NativeNamespace::Ui),
    ("ui.widget.list", NativeNamespace::Ui),
    ("ui.widget.prompt", NativeNamespace::Ui),
    ("ui.state.visible", NativeNamespace::Ui),
    ("ui.state.focused", NativeNamespace::Ui),
    ("ui.state.interactive", NativeNamespace::Ui),
    ("ui.state.keep_out", NativeNamespace::Ui),
    // 3. obs.* (10 keys — Maelstrom Surface plane)
    ("obs.vital.health_ratio", NativeNamespace::Obs),
    ("obs.vital.secondary_ratio", NativeNamespace::Obs),
    ("obs.vital.stamina_ratio", NativeNamespace::Obs),
    ("obs.ui.prompt_text", NativeNamespace::Obs),
    ("obs.ui.objective_text", NativeNamespace::Obs),
    ("obs.ui.score_text", NativeNamespace::Obs),
    ("obs.ui.modal_open", NativeNamespace::Obs),
    ("obs.ui.dialogue_open", NativeNamespace::Obs),
    ("obs.nav.bearing_candidate", NativeNamespace::Obs),
    ("obs.audio.cue_triggered", NativeNamespace::Obs),
    ("obs.activity.failed", NativeNamespace::Obs),
    // Signed round result of the open activity: +1 won, -1 lost, 0 between rounds.
    ("obs.activity.result", NativeNamespace::Obs),
    ("obs.activity.succeeded", NativeNamespace::Obs),
    ("obs.arena.round", NativeNamespace::Obs),
    ("obs.arena.action_points", NativeNamespace::Obs),
    ("obs.res.defence_ratio", NativeNamespace::Obs),
    ("obs.res.progression_ratio", NativeNamespace::Obs),
    ("obs.res.special_ratio", NativeNamespace::Obs),
    ("obs.res.amount", NativeNamespace::Obs),
    ("obs.hazard.lane_offset", NativeNamespace::Obs),
    ("obs.affordance.stage", NativeNamespace::Obs),
    // 4. backend.* (11 keys — Marionette Process / Save plane)
    ("backend.vital.health_ratio", NativeNamespace::Backend),
    ("backend.vital.secondary_ratio", NativeNamespace::Backend),
    ("backend.spatial.pose3d", NativeNamespace::Backend),
    ("backend.spatial.yaw_rad", NativeNamespace::Backend),
    ("backend.spatial.aabb_min", NativeNamespace::Backend),
    ("backend.spatial.aabb_max", NativeNamespace::Backend),
    ("backend.spatial.velocity3d", NativeNamespace::Backend),
    ("backend.world.zone_id", NativeNamespace::Backend),
    ("backend.world.epoch_or_seed", NativeNamespace::Backend),
    ("backend.combat.phase", NativeNamespace::Backend),
    ("backend.combat.round", NativeNamespace::Backend),
    ("backend.ui.window_visible", NativeNamespace::Backend),
    ("backend.ui.window_rect", NativeNamespace::Backend),
    ("backend.build.drift_state", NativeNamespace::Backend),
    // 5. act.* (16 keys — Lease-gated intent slots)
    ("act.navigate.forward", NativeNamespace::Act),
    ("act.navigate.backward", NativeNamespace::Act),
    ("act.navigate.strafe_left", NativeNamespace::Act),
    ("act.navigate.strafe_right", NativeNamespace::Act),
    ("act.navigate.move_up", NativeNamespace::Act),
    ("act.navigate.move_down", NativeNamespace::Act),
    ("act.navigate.jump", NativeNamespace::Act),
    ("act.navigate.sprint", NativeNamespace::Act),
    ("act.navigate.sneak", NativeNamespace::Act),
    ("act.navigate.fast_travel", NativeNamespace::Act),
    ("act.manipulate.interact", NativeNamespace::Act),
    ("act.manipulate.primary_use", NativeNamespace::Act),
    ("act.manipulate.open_inventory", NativeNamespace::Act),
    ("act.manipulate.cast_or_catch", NativeNamespace::Act),
    ("act.communicate.advance_dialogue", NativeNamespace::Act),
    ("act.communicate.dismiss_modal", NativeNamespace::Act),
    ("act.secure.evade_or_retreat", NativeNamespace::Act),
    // 6. knowledge.* (37 keys — Static domain relations & properties)
    ("knowledge.rel.drops_item", NativeNamespace::Knowledge),
    ("knowledge.rel.located_in_zone", NativeNamespace::Knowledge),
    ("knowledge.rel.requires_tool", NativeNamespace::Knowledge),
    ("knowledge.rel.unlocks_quest", NativeNamespace::Knowledge),
    (
        "knowledge.prop.element_or_school",
        NativeNamespace::Knowledge,
    ),
    ("knowledge.prop.stack_limit", NativeNamespace::Knowledge),
    ("knowledge.prop.variant_code", NativeNamespace::Knowledge),
    // Archetype facts an installed asset states (PROP-ASSET-CODEX-01): the pre-context that
    // lets a sighting be read like a labelled hitbox (name, health, size, threat). Sizes and
    // speeds are in the game's own units; list relations are `|`-joined archetype ids.
    ("knowledge.prop.display_name", NativeNamespace::Knowledge),
    ("knowledge.prop.health_max", NativeNamespace::Knowledge),
    ("knowledge.prop.hitbox_width", NativeNamespace::Knowledge),
    ("knowledge.prop.hitbox_height", NativeNamespace::Knowledge),
    ("knowledge.prop.move_speed", NativeNamespace::Knowledge),
    ("knowledge.prop.aggro_radius", NativeNamespace::Knowledge),
    ("knowledge.prop.attack_damage", NativeNamespace::Knowledge),
    ("knowledge.prop.harm_modes", NativeNamespace::Knowledge),
    ("knowledge.rel.targets", NativeNamespace::Knowledge),
    (
        "knowledge.rel.targets_when_provoked",
        NativeNamespace::Knowledge,
    ),
    ("knowledge.rel.avoids", NativeNamespace::Knowledge),
    ("knowledge.rel.tempted_by", NativeNamespace::Knowledge),
    // Pack fact tables under `/knowledge/...` (`crate::knowledge_tables`): topology (regions,
    // links, anchors), abilities, recipes, the affinity matrix and modifiers. Relations hold
    // the related record's id as the pack spells it; lists are `|`-joined.
    ("knowledge.rel.part_of", NativeNamespace::Knowledge),
    ("knowledge.rel.links_from", NativeNamespace::Knowledge),
    ("knowledge.rel.links_to", NativeNamespace::Knowledge),
    ("knowledge.prop.transition_kind", NativeNamespace::Knowledge),
    ("knowledge.prop.travel_cost", NativeNamespace::Knowledge),
    ("knowledge.prop.is_safe_hub", NativeNamespace::Knowledge),
    ("knowledge.prop.position", NativeNamespace::Knowledge),
    ("knowledge.prop.aliases", NativeNamespace::Knowledge),
    ("knowledge.prop.category", NativeNamespace::Knowledge),
    ("knowledge.prop.resource_cost", NativeNamespace::Knowledge),
    ("knowledge.prop.cooldown_ms", NativeNamespace::Knowledge),
    ("knowledge.rel.produces", NativeNamespace::Knowledge),
    ("knowledge.rel.consumes", NativeNamespace::Knowledge),
    ("knowledge.rel.requires_station", NativeNamespace::Knowledge),
    ("knowledge.rel.attacker_kind", NativeNamespace::Knowledge),
    ("knowledge.rel.defender_kind", NativeNamespace::Knowledge),
    ("knowledge.prop.multiplier", NativeNamespace::Knowledge),
    ("knowledge.rel.converts_to", NativeNamespace::Knowledge),
];

/// Validated member of [`FROZEN_NATIVE_LEXICON`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NativeLabel {
    key: &'static str,
    namespace: NativeNamespace,
}

impl NativeLabel {
    /// Resolves `raw` against [`FROZEN_NATIVE_LEXICON`], failing closed on unknown keys.
    pub fn parse(raw: &str) -> Result<Self, String> {
        for &(key, namespace) in FROZEN_NATIVE_LEXICON {
            if key == raw {
                return Ok(Self { key, namespace });
            }
        }
        Err(format!(
            "unknown native lexicon label '{raw}' (not in FROZEN_NATIVE_LEXICON)"
        ))
    }

    /// Canonical static key string (`"reality.entity.hostile"`, `"obs.vital.health_ratio"`, etc.).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.key
    }

    /// Canonical namespace of this label.
    #[must_use]
    pub const fn namespace(self) -> NativeNamespace {
        self.namespace
    }

    /// Converts this frozen label into a validated [`LogicalKey`].
    pub fn to_logical_key(self) -> Result<LogicalKey, String> {
        LogicalKey::new(self.key)
    }
}

impl fmt::Display for NativeLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key)
    }
}

impl Serialize for NativeLabel {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key)
    }
}

impl<'de> Deserialize<'de> for NativeLabel {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(de::Error::custom)
    }
}

/// Composable preset skeleton subtrees instantiated in [`ShadowEcsWorld`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkeletonPreset {
    /// Standard HUD vitals (`health`, `secondary`, `stamina`) and `interact`/`objective` prompts.
    VitalHud,
    /// Modal window stack with `primary_window`, `tabs`, `slot_grid`, and `confirm_dialog`.
    ModalSlotInventory,
    /// Continuous or instanced 3D zone with `player`, `occupants`, `affordances`, `connectors`, `hazards`.
    #[serde(rename = "spatial_3d_zone")]
    Spatial3dZone,
    /// Turn-based encounter arena (`duel_arena`, `allies`, `hostiles`) and `planning_banner`/`hand_tray`.
    TurnTacticalArena,
    /// Survival/voxel HUD extensions (`hotbar`, `crosshair`, and `/world/active_zone/voxel_focus`).
    ContinuousSurvivalHotbar,
    /// 2D reflex playfield (`/world/arena_2d/avatar`, `/world/arena_2d/hazards`, `/ui/hud/score`).
    #[serde(rename = "reflex_2d_arena")]
    Reflex2dArena,
    /// Activity or minigame panel (`/ui/minigame`: `board`, `prompt_banner`, `reward_area`, `exit`).
    MinigamePanel,
    /// Character or save-slot picker before play (`/ui/session_select`: `slots`, `confirm`).
    SessionSelect,
    /// Secondary resource bars beside the vitals (`/ui/hud/resources`: `defence`,
    /// `progression`, `special` as ratios; `energy`, `currency` as amounts).
    ResourcePools,
}

/// Surface UI node binding declared by a game's Maelstrom adapter (`AttachmentPlane::Surface`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceUiMountSpec {
    /// Game-local mount identifier (`"w101.hud.health"`, `"mc.hud.hearts"`).
    pub mount_id: String,
    /// Target path in the preset Shadow-ECS skeleton (`"/ui/hud/health"`).
    pub skeleton_path: String,
    /// Normalized widget kind rendered at this node.
    pub widget_kind: UiWidgetKind,
    /// Optional dotted ROI reference into `hud-calib.json` (`"hud.health"`, `"backpack.quickSellButton"`).
    #[serde(default)]
    pub roi_ref: Option<String>,
    /// Optional sensor key in `manifest.json` `provides_data` (`"vital.health_ratio"`).
    #[serde(default)]
    pub sensor_ref: Option<String>,
    /// Native `obs.*` label emitted when `sensor_ref` or UI state updates.
    #[serde(default)]
    pub obs_label: Option<NativeLabel>,
    /// Additional `ui.*` or `reality.*` marker components attached to this skeleton node.
    #[serde(default)]
    pub extra_components: Vec<NativeLabel>,
    /// When `true`, any mutating command targeting this node or its descendants is vetoed.
    #[serde(default)]
    pub keep_out: bool,
}

/// Surface action binding declared by a game's Maelstrom adapter (`AttachmentPlane::Surface`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceActionMountSpec {
    /// Key in `manifest.json` `requires_functions` or `skeleton_slots` (`"MoveForward"`, `"Interact"`).
    pub binding_ref: String,
    /// Frozen universal capability verb satisfied by this binding.
    pub verb: CapabilityVerb,
    /// Canonical `act.*` native slot label.
    pub act_label: NativeLabel,
    /// Skeleton subtree governed or mutated by this action (`"/world/active_zone/player"`).
    pub target_skeleton_path: String,
    /// Verification status (`Candidate` vs `Verified`).
    pub status: BindingStatus,
    /// Provenance origin of the binding.
    pub provenance: ProvenanceOrigin,
    /// Reversibility tier enforced prior to dispatch.
    #[serde(default)]
    pub reversibility: ReversibilityTier,
}

/// Maelstrom Surface-plane adapter specification (`AttachmentPlane::Surface`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceAdapterSpec {
    /// Screen-space / UIA / audio mounts onto `/ui/...` and `/world/...` skeleton paths.
    #[serde(default)]
    pub ui_mounts: Vec<SurfaceUiMountSpec>,
    /// OS-input / UI-transaction intent mounts onto skeleton paths.
    #[serde(default)]
    pub action_mounts: Vec<SurfaceActionMountSpec>,
}

/// Operating mode of a game's Marionette Process-plane adapter (`AttachmentPlane::Process`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessAdapterMode {
    /// Live read-only process memory chains and/or engine-internal UI window trees (e.g. W101).
    MemoryAndUiTree,
    /// Read-only world-save decoders and package build-drift inspection (e.g. Minecraft).
    SaveAndPackageOnly,
    /// Pure surface target with no Marionette backend channel (e.g. browser/2D Dodge trainer).
    Unsupported,
}

/// Read-only Marionette channel kind feeding a [`ProcessBackendMountSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProcessChannelKind {
    /// Pointer-chain entry declared in `games/<slug>/memory-bindings.json`.
    MemoryBinding {
        /// Key inside `memory-bindings.json` `bindings` (`"world.player.pose_xyz"`).
        binding_key: String,
    },
    /// Read-only engine-internal UI window path (e.g. `"RootWindow/SpellbookPage"`).
    EngineUiTree {
        /// Slash-delimited internal engine widget path.
        window_path: String,
    },
    /// Read-only world-save artifact field (`"level.spawn_xyz"`, `"player.health_ratio"`).
    SaveArtifact {
        /// Logical save field identifier.
        field_path: String,
    },
    /// Read-only binary/package build-drift check (`"appx_and_pe_drift"`).
    PackageBuild {
        /// Build-drift check identifier.
        check_id: String,
    },
}

/// Process/save mount declared by a game's Marionette adapter (`AttachmentPlane::Process`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessBackendMountSpec {
    /// Game-local backend mount identifier (`"w101.mem.pose"`, `"w101.ui_tree.health_globe"`).
    pub mount_id: String,
    /// Target path in the preset Shadow-ECS skeleton (`"/ui/hud/health"`, `"/world/active_zone/player"`).
    pub skeleton_path: String,
    /// Read-only Marionette data source.
    pub channel: ProcessChannelKind,
    /// Logical key published onto [` crate::logical_contract::LogicalBlackboard `] by this channel.
    pub observation_key: LogicalKey,
    /// Canonical `backend.*` native label.
    pub backend_label: NativeLabel,
    /// Optional numeric tolerance (`>= 0.0`) when reconciling against a paired Surface float reading.
    #[serde(default)]
    pub agreement_tolerance: Option<f64>,
    /// Verification status (`Candidate` vs `Verified`).
    pub status: BindingStatus,
    /// Provenance origin of this backend mount.
    pub provenance: ProvenanceOrigin,
}

/// Marionette Process-plane adapter specification (`AttachmentPlane::Process`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessAdapterSpec {
    /// Capability tier of the Marionette backend for this workspace.
    pub mode: ProcessAdapterMode,
    /// Read-only memory, UI-tree, save, and build-drift mounts.
    #[serde(default)]
    pub backend_mounts: Vec<ProcessBackendMountSpec>,
    /// Record arrays (memory-plane collections) mounted as live instance nodes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collection_mounts: Vec<CollectionMountSpec>,
}

/// Mounts a memory-plane collection (`memory-bindings.json` `collections`) as live instance
/// nodes `<parent_skeleton_path>/<instance_prefix>-<n>`, one per decoded record, with the
/// record's fields stored under the named `backend.*` labels. Game-neutral: an entity list,
/// a projectile list and a hazard list all mount the same way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionMountSpec {
    /// Game-local mount identifier.
    pub mount_id: String,
    /// Collection key in the pack's memory profile.
    pub collection_key: LogicalKey,
    /// Existing skeleton node the instances hang under.
    pub parent_skeleton_path: String,
    /// Instance segment prefix (`[A-Za-z0-9_]`).
    pub instance_prefix: String,
    /// Record field name to the `backend.*` label it is stored under.
    pub field_labels: BTreeMap<String, NativeLabel>,
    /// Qualification trust status.
    pub status: BindingStatus,
}

/// Recursive child node inside a branching [`ArchetypeBlueprint`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchetypeChildBlueprint {
    /// Relative child segment name (`"deck_tab"`, `"quick_sell_button"`, `"aura_hazard"`).
    pub segment: String,
    /// Atomic `reality.*`, `ui.*`, or `knowledge.*` components attached to this child node.
    pub components: Vec<NativeLabel>,
    /// Typed `knowledge.*` or `reality.*` property values on this child node.
    #[serde(default)]
    pub properties: BTreeMap<NativeLabel, LogicalValue>,
    /// Optional widget taxonomy if this child is a UI node.
    #[serde(default)]
    pub widget_kind: Option<UiWidgetKind>,
    /// Optional dotted ROI reference into `hud-calib.json` for UI child nodes.
    #[serde(default)]
    pub roi_ref: Option<String>,
    /// When `true`, mutating actions on this child or its descendants are vetoed.
    #[serde(default)]
    pub keep_out: bool,
    /// Nested child blueprints (bounded by [`MAX_TREE_DEPTH`]).
    #[serde(default)]
    pub children: Vec<ArchetypeChildBlueprint>,
}

/// Multi-component, branching ECS archetype template for a game-specific object or UI window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchetypeBlueprint {
    /// Skeleton path under which instances of this archetype attach (`"/world/active_zone/occupants"`).
    pub parent_skeleton_path: String,
    /// Atomic `reality.*`, `ui.*`, or `knowledge.*` marker components.
    pub components: Vec<NativeLabel>,
    /// Typed `knowledge.*` or `reality.*` attribute payloads.
    #[serde(default)]
    pub properties: BTreeMap<NativeLabel, LogicalValue>,
    /// Optional widget taxonomy when the archetype models a game UI subtree.
    #[serde(default)]
    pub widget_kind: Option<UiWidgetKind>,
    /// When `true`, mutating actions targeting instances of this archetype are vetoed.
    #[serde(default)]
    pub keep_out: bool,
    /// Qualification status (`Candidate` vs `Verified`).
    pub status: BindingStatus,
    /// Provenance of this archetype mapping.
    pub provenance: ProvenanceOrigin,
    /// Optional branching child sub-entities (e.g. UI tabs/buttons or boss hazard auras).
    #[serde(default)]
    pub children: Vec<ArchetypeChildBlueprint>,
}

/// Complete per-workspace dual-plane lexicon and Shadow-ECS mapping (`games/<slug>/lexicon.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameLexiconPack {
    /// Schema version (must equal [`LEXICON_PACK_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Canonical lowercase workspace identifier (`"w101"`, `"minecraft"`, `"dodge"`).
    pub workspace_id: String,
    /// Pack revision matching `manifest.json` `pack_revision`.
    pub pack_revision: String,
    /// Pinned build fingerprint or `"auto"` matching `manifest.json`.
    pub game_build_fingerprint: String,
    /// Composable preset skeleton subtrees instantiated for this game.
    pub presets: Vec<SkeletonPreset>,
    /// Maelstrom `Surface`-plane adapter mounts.
    pub maelstrom_surface: SurfaceAdapterSpec,
    /// Marionette `Process`-plane adapter mounts.
    pub marionette_process: ProcessAdapterSpec,
    /// Game-local entity and UI-subtree archetypes keyed by `"<workspace_id>:<local_id>"`.
    #[serde(default)]
    pub archetypes: BTreeMap<String, ArchetypeBlueprint>,
    /// Mapping from frozen [`CapabilityVerb`]s to concrete `manifest.json` capability names.
    #[serde(default)]
    pub verb_bindings: BTreeMap<CapabilityVerb, Vec<String>>,
    /// Pack artifacts deliberately left without a skeleton mount, keyed
    /// `<sensor|control|memory|collection>:<id>`, each with the reason. The coverage audit
    /// (`crate::skeleton_coverage`) fails a pack whose artifact is neither mounted nor listed
    /// here, so a gap is always a recorded decision.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deferred_mounts: BTreeMap<String, String>,
    /// Static fact tables from the pack's own files, mounted under `/knowledge/...`
    /// (`crate::knowledge_tables`). Checked here by shape; the files by the pack check.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knowledge_mounts: Vec<crate::knowledge_tables::KnowledgeMountSpec>,
    /// Pack activity files mounted under `/activities/<id>` (`crate::activities`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activity_mounts: Vec<crate::activities::ActivityMountSpec>,
    /// Pack policy objects mounted as `/policy/<domain>#<key>` tags (`crate::policy_tables`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub policy_mounts: Vec<crate::policy_tables::PolicyMountSpec>,
    /// Primitive files whose preconditions and effects become tag contacts on
    /// `requires_functions` (`crate::function_conditions`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub condition_mounts: Vec<crate::function_conditions::ConditionMountSpec>,
    /// Library decision programs this pack runs, with their template parameters
    /// (`crate::rung_library`). The pack check builds each and requires its inputs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rung_programs: Vec<crate::rung_library::RungProgramUse>,
    /// Which manifest function serves each card coil those programs energize, or why none
    /// does (`crate::card_router`). The pack check requires an entry for every coil.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub card_bindings: BTreeMap<String, crate::card_router::CardBindingSpec>,
}

/// Artifact kinds a [`GameLexiconPack::deferred_mounts`] key may name.
pub const DEFERRED_MOUNT_KINDS: &[&str] =
    &["sensor", "control", "memory", "collection", "file", "roi"];

fn validate_skeleton_path(path: &str) -> Result<u8, String> {
    if !path.starts_with('/') || path.len() < 2 {
        return Err(format!("skeleton path '{path}' must start with '/'"));
    }
    if path.ends_with('/') {
        return Err(format!("skeleton path '{path}' must not end with '/'"));
    }
    let mut depth = 0u8;
    for seg in &path[1..].split('/').collect::<Vec<_>>() {
        if seg.is_empty() {
            return Err(format!("skeleton path '{path}' contains an empty segment"));
        }
        if !seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b':' || b == b'#')
        {
            return Err(format!(
                "skeleton path '{path}' contains invalid characters in segment '{seg}'"
            ));
        }
        depth = depth.saturating_add(1);
    }
    if depth > MAX_TREE_DEPTH {
        return Err(format!(
            "skeleton path '{path}' depth {depth} exceeds MAX_TREE_DEPTH ({MAX_TREE_DEPTH})"
        ));
    }
    Ok(depth)
}

fn validate_archetype_components(
    owner: &str,
    components: &[NativeLabel],
    properties: &BTreeMap<NativeLabel, LogicalValue>,
) -> Result<(), String> {
    if components.is_empty() {
        return Err(format!(
            "archetype '{owner}' must declare at least 1 component"
        ));
    }
    for comp in components {
        if !matches!(
            comp.namespace(),
            NativeNamespace::Reality | NativeNamespace::Ui | NativeNamespace::Knowledge
        ) {
            return Err(format!(
                "archetype '{owner}' component '{comp}' must be in reality.*, ui.*, or knowledge.*"
            ));
        }
    }
    for (prop_key, val) in properties {
        if !matches!(
            prop_key.namespace(),
            NativeNamespace::Knowledge | NativeNamespace::Reality | NativeNamespace::Ui
        ) {
            return Err(format!(
                "archetype '{owner}' property '{prop_key}' must be in knowledge.*, reality.*, or ui.*"
            ));
        }
        val.validate()?;
    }
    Ok(())
}

fn validate_child_blueprint(
    owner: &str,
    child: &ArchetypeChildBlueprint,
    current_depth: u8,
) -> Result<(), String> {
    if current_depth > MAX_TREE_DEPTH {
        return Err(format!(
            "archetype '{owner}' child '{}' exceeds MAX_TREE_DEPTH ({MAX_TREE_DEPTH})",
            child.segment
        ));
    }
    if child.segment.is_empty()
        || !child
            .segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "archetype '{owner}' has invalid child segment '{}'",
            child.segment
        ));
    }
    let scoped = format!("{owner}/{}", child.segment);
    validate_archetype_components(&scoped, &child.components, &child.properties)?;
    let mut seen = BTreeSet::new();
    for grand in &child.children {
        if !seen.insert(grand.segment.as_str()) {
            return Err(format!(
                "archetype '{scoped}' declares duplicate child segment '{}'",
                grand.segment
            ));
        }
        validate_child_blueprint(&scoped, grand, current_depth.saturating_add(1))?;
    }
    Ok(())
}

impl GameLexiconPack {
    /// Parses and validates a [`GameLexiconPack`] from bounded JSON text, including skeleton tree checks.
    pub fn from_json(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_LEXICON_JSON_BYTES {
            return Err(format!(
                "lexicon pack JSON length {} exceeds {MAX_LEXICON_JSON_BYTES} bytes",
                raw.len()
            ));
        }
        let pack: Self =
            serde_json::from_str(raw).map_err(|e| format!("lexicon JSON parse error: {e}"))?;
        pack.validate()?;
        let _ = ShadowEcsWorld::from_pack(&pack)?;
        Ok(pack)
    }

    /// Validates schema, namespace rules, read-only Marionette invariants, and archetype bounds.
    pub fn validate(&self) -> Result<(), String> {
        for (coil, binding) in &self.card_bindings {
            binding.validate(coil)?;
        }
        if self.schema_version != LEXICON_PACK_SCHEMA_VERSION {
            return Err(format!(
                "unsupported lexicon schema_version {} (expected {LEXICON_PACK_SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        if self.workspace_id.trim().is_empty()
            || !self
                .workspace_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return Err(
                "workspace_id must be non-empty lowercase ASCII alphanumeric/'-'/'_'".into(),
            );
        }
        if self.pack_revision.trim().is_empty() {
            return Err("pack_revision must not be empty".into());
        }
        if self.game_build_fingerprint.trim().is_empty() {
            return Err("game_build_fingerprint must not be empty".into());
        }
        if self.presets.is_empty() {
            return Err("lexicon pack must declare at least one SkeletonPreset".into());
        }

        let mut seen_ui_ids = BTreeSet::new();
        let mut seen_ui_paths = BTreeSet::new();
        for mount in &self.maelstrom_surface.ui_mounts {
            if mount.mount_id.trim().is_empty() {
                return Err("surface ui_mount mount_id cannot be empty".into());
            }
            if !seen_ui_ids.insert(mount.mount_id.as_str()) {
                return Err(format!("duplicate surface ui_mount '{}'", mount.mount_id));
            }
            validate_skeleton_path(&mount.skeleton_path)?;
            if !seen_ui_paths.insert(mount.skeleton_path.as_str()) {
                return Err(format!(
                    "ambiguous surface ui_mount: multiple mounts target '{}'",
                    mount.skeleton_path
                ));
            }
            if let Some(obs) = mount.obs_label {
                if obs.namespace() != NativeNamespace::Obs {
                    return Err(format!(
                        "surface ui_mount '{}' obs_label '{obs}' must be in obs.* namespace",
                        mount.mount_id
                    ));
                }
            }
            if mount.sensor_ref.is_some() && mount.obs_label.is_none() {
                return Err(format!(
                    "surface ui_mount '{}' with sensor_ref must declare obs_label",
                    mount.mount_id
                ));
            }
            for extra in &mount.extra_components {
                if !matches!(
                    extra.namespace(),
                    NativeNamespace::Ui | NativeNamespace::Reality
                ) {
                    return Err(format!(
                        "surface ui_mount '{}' extra component '{extra}' must be in ui.* or reality.*",
                        mount.mount_id
                    ));
                }
            }
        }

        let mut seen_action_refs = BTreeSet::new();
        for act in &self.maelstrom_surface.action_mounts {
            if act.binding_ref.trim().is_empty() {
                return Err("surface action_mount binding_ref cannot be empty".into());
            }
            if !seen_action_refs.insert(act.binding_ref.as_str()) {
                return Err(format!(
                    "duplicate surface action_mount for binding_ref '{}'",
                    act.binding_ref
                ));
            }
            if act.act_label.namespace() != NativeNamespace::Act {
                return Err(format!(
                    "surface action_mount '{}' label '{}' must be in act.* namespace",
                    act.binding_ref, act.act_label
                ));
            }
            validate_skeleton_path(&act.target_skeleton_path)?;
        }

        if self.marionette_process.mode == ProcessAdapterMode::Unsupported
            && !self.marionette_process.backend_mounts.is_empty()
        {
            return Err(
                "marionette_process with mode 'unsupported' cannot declare backend_mounts".into(),
            );
        }
        let mut seen_backend_ids = BTreeSet::new();
        let mut seen_backend_paths = BTreeSet::new();
        for b in &self.marionette_process.backend_mounts {
            if b.mount_id.trim().is_empty() {
                return Err("backend_mount mount_id cannot be empty".into());
            }
            if !seen_backend_ids.insert(b.mount_id.as_str()) {
                return Err(format!("duplicate backend_mount '{}'", b.mount_id));
            }
            validate_skeleton_path(&b.skeleton_path)?;
            if !seen_backend_paths.insert((b.skeleton_path.as_str(), b.backend_label)) {
                return Err(format!(
                    "duplicate backend_mount on '{}' for label '{}'",
                    b.skeleton_path, b.backend_label
                ));
            }
            if b.backend_label.namespace() != NativeNamespace::Backend {
                return Err(format!(
                    "backend_mount '{}' label '{}' must be in backend.* namespace",
                    b.mount_id, b.backend_label
                ));
            }
            if let Some(tol) = b.agreement_tolerance {
                if !tol.is_finite() || tol < 0.0 {
                    return Err(format!(
                        "backend_mount '{}' has invalid agreement_tolerance",
                        b.mount_id
                    ));
                }
            }
            let channel_text = match &b.channel {
                ProcessChannelKind::MemoryBinding { binding_key } => {
                    if self.marionette_process.mode != ProcessAdapterMode::MemoryAndUiTree {
                        return Err(format!(
                            "backend_mount '{}' uses memory_binding but adapter mode is {:?}",
                            b.mount_id, self.marionette_process.mode
                        ));
                    }
                    binding_key.as_str()
                }
                ProcessChannelKind::EngineUiTree { window_path } => {
                    if self.marionette_process.mode != ProcessAdapterMode::MemoryAndUiTree {
                        return Err(format!(
                            "backend_mount '{}' uses engine_ui_tree but adapter mode is {:?}",
                            b.mount_id, self.marionette_process.mode
                        ));
                    }
                    window_path.as_str()
                }
                ProcessChannelKind::SaveArtifact { field_path } => field_path.as_str(),
                ProcessChannelKind::PackageBuild { check_id } => check_id.as_str(),
            };
            if channel_text.trim().is_empty() {
                return Err(format!(
                    "backend_mount '{}' channel identifier cannot be empty",
                    b.mount_id
                ));
            }
            let lower = channel_text.to_ascii_lowercase();
            let obs_lower = b.observation_key.as_str().to_ascii_lowercase();
            for banned in FORBIDDEN_PROCESS_CHANNEL_VERBS {
                if lower.contains(banned) || obs_lower.contains(banned) {
                    return Err(format!(
                        "backend_mount '{}' violates read-only Marionette boundary ('{banned}')",
                        b.mount_id
                    ));
                }
            }
        }

        let mut seen_collections: Vec<&str> = Vec::new();
        for c in &self.marionette_process.collection_mounts {
            if self.marionette_process.mode != ProcessAdapterMode::MemoryAndUiTree {
                return Err(format!(
                    "collection_mount '{}' reads memory but adapter mode is {:?}",
                    c.mount_id, self.marionette_process.mode
                ));
            }
            if c.mount_id.trim().is_empty() || seen_collections.contains(&c.mount_id.as_str()) {
                return Err(format!(
                    "collection_mount '{}' empty or duplicated",
                    c.mount_id
                ));
            }
            seen_collections.push(c.mount_id.as_str());
            validate_skeleton_path(&c.parent_skeleton_path)?;
            if c.instance_prefix.is_empty()
                || !c
                    .instance_prefix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(format!(
                    "collection_mount '{}' instance_prefix must be [A-Za-z0-9_]+",
                    c.mount_id
                ));
            }
            if c.field_labels.is_empty() {
                return Err(format!("collection_mount '{}' maps no fields", c.mount_id));
            }
            for label in c.field_labels.values() {
                if label.namespace() != NativeNamespace::Backend {
                    return Err(format!(
                        "collection_mount '{}' field label '{}' must be backend.*",
                        c.mount_id,
                        label.as_str()
                    ));
                }
            }
        }

        let expected_prefix = format!("{}:", self.workspace_id);
        for (arch_id, arch) in &self.archetypes {
            let Some(local) = arch_id.strip_prefix(&expected_prefix) else {
                return Err(format!(
                    "archetype '{arch_id}' must start with workspace prefix '{expected_prefix}'"
                ));
            };
            if local.is_empty()
                || !local
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err(format!(
                    "archetype '{arch_id}' has invalid local identifier"
                ));
            }
            let parent_depth = validate_skeleton_path(&arch.parent_skeleton_path)?;
            let arch_depth = parent_depth.saturating_add(1);
            if arch_depth > MAX_TREE_DEPTH {
                return Err(format!(
                    "archetype '{arch_id}' under '{}' exceeds MAX_TREE_DEPTH",
                    arch.parent_skeleton_path
                ));
            }
            validate_archetype_components(arch_id, &arch.components, &arch.properties)?;
            let mut seen_children = BTreeSet::new();
            for child in &arch.children {
                if !seen_children.insert(child.segment.as_str()) {
                    return Err(format!(
                        "archetype '{arch_id}' declares duplicate child segment '{}'",
                        child.segment
                    ));
                }
                validate_child_blueprint(arch_id, child, arch_depth.saturating_add(1))?;
            }
        }

        for (verb, targets) in &self.verb_bindings {
            if targets.is_empty() {
                return Err(format!("verb_bindings for {verb:?} cannot be empty"));
            }
            for target in targets {
                if target.trim().is_empty() {
                    return Err(format!(
                        "verb_bindings for {verb:?} contains a blank capability reference"
                    ));
                }
            }
        }
        for (key, reason) in &self.deferred_mounts {
            let known = key.split_once(':').is_some_and(|(kind, id)| {
                DEFERRED_MOUNT_KINDS.contains(&kind) && !id.trim().is_empty()
            });
            if !known {
                return Err(format!(
                    "deferred_mounts key '{key}' must be <sensor|control|memory|collection|file|roi>:<id>"
                ));
            }
            if reason.trim().is_empty() {
                return Err(format!("deferred_mounts '{key}' needs a reason"));
            }
        }
        let mut knowledge_ids = BTreeSet::new();
        for k in &self.knowledge_mounts {
            k.validate()?;
            if !knowledge_ids.insert(k.mount_id.as_str()) {
                return Err(format!("duplicate knowledge mount '{}'", k.mount_id));
            }
        }
        let mut activity_ids = BTreeSet::new();
        for a in &self.activity_mounts {
            a.validate()?;
            if !activity_ids.insert(a.mount_id.as_str()) {
                return Err(format!("duplicate activity mount '{}'", a.mount_id));
            }
        }
        let mut condition_ids = BTreeSet::new();
        for c in &self.condition_mounts {
            c.validate()?;
            if !condition_ids.insert(c.mount_id.as_str()) {
                return Err(format!("duplicate condition mount '{}'", c.mount_id));
            }
        }
        let mut policy_ids = BTreeSet::new();
        let mut policy_domains = BTreeSet::new();
        for p in &self.policy_mounts {
            p.validate()?;
            if !policy_ids.insert(p.mount_id.as_str()) || !policy_domains.insert(p.domain.as_str())
            {
                return Err(format!(
                    "policy mount '{}' repeats a mount id or domain",
                    p.mount_id
                ));
            }
        }
        Ok(())
    }

    /// Cross-validates this lexicon pack against its sibling [`AdapterManifest`].
    pub fn validate_against_manifest(&self, manifest: &AdapterManifest) -> Result<(), String> {
        self.validate()?;
        if self.workspace_id != manifest.game_id {
            return Err(format!(
                "lexicon workspace_id '{}' != manifest game_id '{}'",
                self.workspace_id, manifest.game_id
            ));
        }
        if self.pack_revision != manifest.pack_revision {
            return Err(format!(
                "lexicon pack_revision '{}' != manifest pack_revision '{}'",
                self.pack_revision, manifest.pack_revision
            ));
        }
        if let Some(fp) = &manifest.game_build_fingerprint {
            if &self.game_build_fingerprint != fp {
                return Err(format!(
                    "lexicon game_build_fingerprint '{}' != manifest '{}'",
                    self.game_build_fingerprint, fp
                ));
            }
        }
        for ui in &self.maelstrom_surface.ui_mounts {
            if let Some(sensor) = &ui.sensor_ref {
                if !manifest.provides_data.contains_key(sensor) {
                    return Err(format!(
                        "surface ui_mount '{}' references sensor_ref '{sensor}' missing from manifest provides_data",
                        ui.mount_id
                    ));
                }
            }
        }
        for act in &self.maelstrom_surface.action_mounts {
            let in_req = manifest.requires_functions.contains_key(&act.binding_ref);
            let in_skel = manifest.skeleton_slots.contains_key(&act.binding_ref);
            if !in_req && !in_skel {
                return Err(format!(
                    "surface action_mount '{}' missing from manifest requires_functions/skeleton_slots",
                    act.binding_ref
                ));
            }
        }
        for (coil, binding) in &self.card_bindings {
            if let Some(f) = &binding.function {
                if !manifest.requires_functions.contains_key(f)
                    && !manifest.skeleton_slots.contains_key(f)
                {
                    return Err(format!(
                        "card_bindings '{coil}' function '{f}' missing from manifest requires_functions/skeleton_slots"
                    ));
                }
            }
        }
        for (verb, targets) in &self.verb_bindings {
            for target in targets {
                let known = manifest.requires_functions.contains_key(target)
                    || manifest.skeleton_slots.contains_key(target)
                    || manifest.provides_data.contains_key(target);
                if !known {
                    return Err(format!(
                        "verb_bindings {verb:?} target '{target}' missing from manifest"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Compact deterministic identifier for an entity inside [`ShadowEcsWorld`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EntityId(pub u32);

/// Timestamped reading captured on one attachment plane (`Surface` or `Process`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaneSample {
    /// Logical key delivered by the upstream producer.
    pub source_key: LogicalKey,
    /// Decoded value payload.
    pub value: LogicalValue,
    /// Monotonic caller-supplied observation timestamp (`ns`).
    pub timestamp_ns: u64,
}

/// Epistemic reconciliation state of a [`ShadowEntityNode`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum NodeEpistemicState {
    /// Neither plane has supplied a fresh observation.
    Unobserved,
    /// Exactly one attached plane supplied a fresh observation.
    SinglePlane {
        /// Plane that supplied the value.
        plane: AttachmentPlane,
        /// Fresh value reported by that plane.
        value: LogicalValue,
    },
    /// Both `Surface` and `Process` planes supplied fresh agreeing observations.
    Confirmed {
        /// Cross-plane agreed value (prefers high-precision `Process` scalar when within tolerance).
        value: LogicalValue,
    },
    /// `Surface` and `Process` planes disagreed beyond tolerance — mutating actions fail closed.
    NeedsRecheck {
        /// Diagnostic mismatch explanation.
        reason: String,
        /// Value seen by Maelstrom `Surface`.
        surface_value: LogicalValue,
        /// Value seen by Marionette `Process`.
        process_value: LogicalValue,
    },
}

/// Domain 1 singleton resource: where the target application is in its macro lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum MacroPhase {
    /// Title or login screen.
    TitleMenu,
    /// Character or world selection screen.
    CharacterOrWorldSelect,
    /// Loading transition; mutating affordances collapse to `HoldSafe`.
    Loading,
    /// Free-roam / hub / sandbox exploration.
    ActiveExploration,
    /// Blocking modal window (`modal_id`).
    ActiveModal {
        /// Identifier of the open modal (`"spellbook"`, `"inventory"`).
        modal_id: String,
    },
    /// Active NPC dialogue or quest-offer prompt.
    ActiveDialogue,
    /// Turn-based tactical encounter (e.g. Wizard101 duel circle).
    ActiveCombatTurnBased,
    /// Real-time combat / hazard evasion.
    ActiveCombatRealTime,
    /// Discrete minigame (e.g. fishing, pet dance, 2D dodge arena).
    ActiveMinigame,
    /// Unrecognized or stale macro state; fails closed to `HoldSafe`.
    #[default]
    Unknown,
}

impl MacroPhase {
    /// Stable integer code for zero-copy [`MultiRadixStateFrame`] projection.
    #[must_use]
    pub const fn to_code(&self) -> u16 {
        match self {
            Self::Unknown => 0,
            Self::TitleMenu => 1,
            Self::CharacterOrWorldSelect => 2,
            Self::Loading => 3,
            Self::ActiveExploration => 4,
            Self::ActiveModal { .. } => 5,
            Self::ActiveDialogue => 6,
            Self::ActiveCombatTurnBased => 7,
            Self::ActiveCombatRealTime => 8,
            Self::ActiveMinigame => 9,
        }
    }

    /// Short uppercase ribbon label for VLM / Studio headers.
    #[must_use]
    pub const fn ribbon_name(&self) -> &'static str {
        match self {
            Self::TitleMenu => "Menu.Title",
            Self::CharacterOrWorldSelect => "Menu.Select",
            Self::Loading => "Loading",
            Self::ActiveExploration => "Active.Exploration",
            Self::ActiveModal { .. } => "Active.Modal",
            Self::ActiveDialogue => "Active.Dialogue",
            Self::ActiveCombatTurnBased => "Active.Combat.TurnBased",
            Self::ActiveCombatRealTime => "Active.Combat.RealTime",
            Self::ActiveMinigame => "Active.Minigame",
            Self::Unknown => "Unknown",
        }
    }
}

/// Domain 2 spatial model component of [`SpaceTimeTopology`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceModel {
    /// Continuous 3D world traversal.
    FreeRoam3D,
    /// Discrete tactical slots/circles (e.g. W101 duel ring).
    TacticalRing,
    /// Discrete 2D grid (e.g. Potion Motion / crafting).
    Grid2D,
    /// Continuous 2D arena (e.g. Dodge).
    Arena2D,
    /// 2D UI menu/modal graph.
    Menu2D,
    /// Unknown spatial topology.
    #[default]
    Unknown,
}

/// Domain 2 time model component of [`SpaceTimeTopology`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeModel {
    /// Continuous real-time ticks.
    RealTime,
    /// Turn-based planning window owned by the player.
    TurnBasedPlayerWindow,
    /// Turn-based animation / opponent resolution window; collapses to `HoldSafe`.
    TurnBasedWaiting,
    /// Paused state; collapses to `HoldSafe`.
    Paused,
    /// Unknown time regime; collapses to `HoldSafe`.
    #[default]
    Unknown,
}

/// Domain 2 singleton resource: current spatial and temporal regime (supports intra-game shifts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpaceTimeTopology {
    /// Current spatial representation.
    pub space: SpaceModel,
    /// Current temporal execution model.
    pub time: TimeModel,
}

/// Domain 4 reservoir category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolKind {
    /// Primary survival/vitality pool (HP / Hearts).
    Health,
    /// Secondary casting/power pool (Mana / Pips).
    Secondary,
    /// Energy / Hunger / Stamina pool.
    Stamina,
    /// In-game currency / gold / crowns (subject to `reserved_floor` keep-out).
    Currency,
}

/// Normalized resource reservoir tracked in [`ObjectiveEconomyResource`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourcePool {
    /// Pool category.
    pub kind: PoolKind,
    /// Current measured amount.
    pub current: f64,
    /// Maximum pool capacity.
    pub max: f64,
    /// Normalized `0.0..=1.0` ratio.
    pub ratio: f64,
    /// Hard floor below which spending affordances are suppressed (`>= 0.0`).
    pub reserved_floor: f64,
}

/// Domain 4 normalized goal category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalizedObjectiveKind {
    /// Defeat or neutralize a hostile entity.
    DefeatTarget,
    /// Traverse to a target point or zone.
    ReachPoint,
    /// Acquire or harvest an item/resource.
    AcquireItem,
    /// Restore or protect survival vitals (`Health` / `Stamina`).
    MaintainVitals,
    /// Clear a blocking modal or dialogue.
    ClearModal,
    /// Complete a discrete minigame round.
    CompleteMinigame,
}

/// Active goal tracked in [`ObjectiveEconomyResource`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedObjective {
    /// Stable objective identifier.
    pub objective_id: String,
    /// Game-neutral goal kind.
    pub kind: NormalizedObjectiveKind,
    /// Optional target archetype or skeleton path hint.
    pub target_label: Option<String>,
    /// Priority weight (`0..=255`, higher is more urgent).
    pub priority: u8,
    /// Completion flag.
    pub completed: bool,
}

/// Domain 4 singleton resource: normalized economy pools and active objectives.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ObjectiveEconomyResource {
    /// Tracked normalized resource reservoirs.
    pub pools: BTreeMap<PoolKind, ResourcePool>,
    /// Ordered active objectives.
    pub objectives: Vec<NormalizedObjective>,
}

/// Spatial overlay anchor binding Marionette truth & `[A#]` tags onto Maelstrom frame space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "anchor", rename_all = "snake_case")]
pub enum OverlayAnchor {
    /// Bound directly to a Maelstrom UI element or vision bounding box.
    ScreenRect {
        /// Left X pixel coordinate.
        x: i32,
        /// Top Y pixel coordinate.
        y: i32,
        /// Width in pixels.
        w: i32,
        /// Height in pixels.
        h: i32,
    },
    /// Projected from Marionette's 3D world coords onto client 2D screen coordinates.
    WorldProjected {
        /// Projected X pixel coordinate.
        screen_x: i32,
        /// Projected Y pixel coordinate.
        screen_y: i32,
    },
    /// No spatial location -> rendered in the 24px Top Header Ribbon.
    #[default]
    HeaderRibbon,
}

/// Domain 5 abstract legal action variant synthesized from current Phase + Entities + Economy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AffordanceAction {
    /// Normalized 2D movement direction (`dx, dy` in `-1.0..=1.0`).
    MoveVector {
        /// Right/Left component.
        dx: f32,
        /// Forward/Backward component.
        dy: f32,
    },
    /// Interact with an adjacent prompt, NPC, lever, or harvestable affordance.
    InteractTarget,
    /// Select a target entity (e.g. enemy or inventory slot).
    SelectTarget,
    /// Execute a named card, spell, or ability.
    ExecuteAbility {
        /// Ability or card identifier.
        ability_id: String,
    },
    /// Advance an open dialogue prompt.
    AdvanceDialogue,
    /// Dismiss a blocking modal window.
    DismissModal,
    /// Open inventory / spellbook modal.
    OpenInventory,
    /// Pass the current turn cleanly.
    PassTurn,
    /// Zero-input safe hold (mandatory when `Loading`, `Unknown`, `TurnBasedWaiting`, or conflicted).
    HoldSafe,
}

impl AffordanceAction {
    /// Stable compact numeric tag (`0..=9`) for `MultiRadixStateFrame` encoding.
    #[must_use]
    pub const fn code(&self) -> u16 {
        match self {
            Self::HoldSafe => 0,
            Self::MoveVector { .. } => 1,
            Self::InteractTarget => 2,
            Self::SelectTarget => 3,
            Self::ExecuteAbility { .. } => 4,
            Self::AdvanceDialogue => 5,
            Self::DismissModal => 6,
            Self::OpenInventory => 7,
            Self::PassTurn => 8,
        }
    }
}

/// Domain 5 vetted legal move synthesized by the adapter and consumed by [`EmulatorBrain`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegalAffordance {
    /// Unique Set-of-Mark ID (`1..=64`) rendered as `[A<mark_id>]` on VLM overlays.
    pub mark_id: u16,
    /// Abstract game-neutral action.
    pub action: AffordanceAction,
    /// Target ECS entity handle, if any.
    pub target_entity: Option<EntityId>,
    /// Target ECS tree path.
    pub target_path: String,
    /// Optional pool debited by this action.
    pub cost_pool: Option<PoolKind>,
    /// Cost magnitude against `cost_pool`.
    pub cost_amount: f64,
    /// Concrete `manifest.json` / `action_mounts` binding ref used during Maelstrom lowering.
    pub binding_ref: Option<String>,
    /// Spatial anchor for VLM Set-of-Mark rendering.
    pub overlay_anchor: OverlayAnchor,
    /// Short semantic category tag (`"Ability.Offensive"`, `"Interact"`, `"Move"`, `"HoldSafe"`).
    pub category_tag: String,
}

/// Abstract decision emitted by [`EmulatorBrain`] referencing a vetted [`LegalAffordance`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbstractIntent {
    /// Selected Set-of-Mark ID (`mark_id` inside the active `&[LegalAffordance]`).
    pub mark_id: u16,
    /// Chosen abstract action.
    pub action: AffordanceAction,
    /// Human-readable audit rationale explaining why the brain chose this affordance.
    pub rationale: String,
}

/// Game-agnostic player emulator brain reading solely Domains 1–5 (`WorldFrame`).
pub struct EmulatorBrain;

impl EmulatorBrain {
    /// Selects one [`AbstractIntent`] from vetted `affordances` using only normalized ECS domains.
    #[must_use]
    pub fn select_intent(
        world: &ShadowEcsWorld,
        affordances: &[LegalAffordance],
    ) -> AbstractIntent {
        let Some(hold) = affordances
            .iter()
            .find(|a| matches!(a.action, AffordanceAction::HoldSafe))
            .or_else(|| affordances.first())
        else {
            return AbstractIntent {
                mark_id: 0,
                action: AffordanceAction::HoldSafe,
                rationale: "empty-affordance-set-fail-closed".into(),
            };
        };

        // Loading / Unknown / TurnBasedWaiting collapse strictly to HoldSafe.
        if matches!(world.macro_phase, MacroPhase::Loading | MacroPhase::Unknown)
            || matches!(
                world.topology.time,
                TimeModel::TurnBasedWaiting | TimeModel::Paused | TimeModel::Unknown
            )
        {
            return AbstractIntent {
                mark_id: hold.mark_id,
                action: AffordanceAction::HoldSafe,
                rationale: "phase-or-time-collapsed-to-hold-safe".into(),
            };
        }

        // Low-health reflex: prioritize recovery ability if health < 0.30.
        let low_hp = world
            .economy
            .pools
            .get(&PoolKind::Health)
            .is_some_and(|p| p.ratio < 0.30);
        if low_hp {
            if let Some(heal) = affordances
                .iter()
                .find(|a| a.category_tag.eq_ignore_ascii_case("Ability.Heal"))
            {
                return AbstractIntent {
                    mark_id: heal.mark_id,
                    action: heal.action.clone(),
                    rationale: "vital-health-low-prioritize-heal".into(),
                };
            }
        }

        match &world.macro_phase {
            MacroPhase::ActiveDialogue => {
                if let Some(adv) = affordances
                    .iter()
                    .find(|a| matches!(a.action, AffordanceAction::AdvanceDialogue))
                {
                    return AbstractIntent {
                        mark_id: adv.mark_id,
                        action: adv.action.clone(),
                        rationale: "advance-active-dialogue".into(),
                    };
                }
            }
            MacroPhase::ActiveModal { .. } => {
                let want_clear = world
                    .economy
                    .objectives
                    .iter()
                    .any(|o| !o.completed && o.kind == NormalizedObjectiveKind::ClearModal);
                if want_clear {
                    if let Some(d) = affordances
                        .iter()
                        .find(|a| matches!(a.action, AffordanceAction::DismissModal))
                    {
                        return AbstractIntent {
                            mark_id: d.mark_id,
                            action: d.action.clone(),
                            rationale: "dismiss-blocking-modal".into(),
                        };
                    }
                }
            }
            MacroPhase::ActiveCombatTurnBased => {
                if let Some(ab) = affordances
                    .iter()
                    .find(|a| matches!(a.action, AffordanceAction::ExecuteAbility { .. }))
                {
                    return AbstractIntent {
                        mark_id: ab.mark_id,
                        action: ab.action.clone(),
                        rationale: "turn-based-execute-affordable-ability".into(),
                    };
                }
                if let Some(sel) = affordances
                    .iter()
                    .find(|a| matches!(a.action, AffordanceAction::SelectTarget))
                {
                    return AbstractIntent {
                        mark_id: sel.mark_id,
                        action: sel.action.clone(),
                        rationale: "turn-based-select-hostile-target".into(),
                    };
                }
                if let Some(pass) = affordances
                    .iter()
                    .find(|a| matches!(a.action, AffordanceAction::PassTurn))
                {
                    return AbstractIntent {
                        mark_id: pass.mark_id,
                        action: pass.action.clone(),
                        rationale: "turn-based-pass-turn".into(),
                    };
                }
            }
            MacroPhase::ActiveExploration
            | MacroPhase::ActiveCombatRealTime
            | MacroPhase::ActiveMinigame => {
                if let Some(interact) = affordances
                    .iter()
                    .find(|a| matches!(a.action, AffordanceAction::InteractTarget))
                {
                    return AbstractIntent {
                        mark_id: interact.mark_id,
                        action: interact.action.clone(),
                        rationale: "interact-with-ready-affordance".into(),
                    };
                }
                if let Some(mv) = affordances
                    .iter()
                    .find(|a| matches!(a.action, AffordanceAction::MoveVector { .. }))
                {
                    return AbstractIntent {
                        mark_id: mv.mark_id,
                        action: mv.action.clone(),
                        rationale: "advance-along-movement-affordance".into(),
                    };
                }
            }
            MacroPhase::TitleMenu
            | MacroPhase::CharacterOrWorldSelect
            | MacroPhase::Loading
            | MacroPhase::Unknown => {}
        }

        AbstractIntent {
            mark_id: hold.mark_id,
            action: hold.action.clone(),
            rationale: "default-safe-fallback".into(),
        }
    }
}

/// Single branching node inside [`ShadowEcsWorld`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowEntityNode {
    /// Unique entity handle within the world.
    pub id: EntityId,
    /// Canonical slash-delimited tree path (`"/ui/hud/health"`, `"/world/active_zone/player"`).
    pub path: String,
    /// Optional parent entity (`None` only for `/world` and `/ui` roots).
    pub parent: Option<EntityId>,
    /// Ordered child entity handles.
    pub children: Vec<EntityId>,
    /// Depth in the hierarchy (`1` for `/world` and `/ui`).
    pub depth: u8,
    /// Optional game archetype provenance (`"w101:enemy-variant-924"`).
    pub archetype_origin: Option<String>,
    /// Atomic native marker/role components attached to this entity.
    pub components: BTreeSet<NativeLabel>,
    /// Typed native property components attached to this entity.
    pub properties: BTreeMap<NativeLabel, LogicalValue>,
    /// Optional normalized UI widget taxonomy.
    pub widget_kind: Option<UiWidgetKind>,
    /// Spatial overlay anchor binding Marionette / SoM labels onto Maelstrom frame space.
    #[serde(default)]
    pub overlay_anchor: OverlayAnchor,
    /// Hard actuation keep-out latch (`true` blocks mutating commands on this node and descendants).
    pub keep_out: bool,
    /// Mounted Maelstrom `Surface` UI binding, if any.
    pub surface_mount: Option<SurfaceUiMountSpec>,
    /// Latest Maelstrom `Surface` reading on this node.
    pub surface_reading: Option<PlaneSample>,
    /// Mounted Marionette `Process` bindings on this node.
    pub process_mounts: Vec<ProcessBackendMountSpec>,
    /// Latest Marionette `Process` reading on this node.
    pub process_reading: Option<PlaneSample>,
    /// Action bindings targeting this node.
    pub action_mounts: Vec<SurfaceActionMountSpec>,
    /// Current cross-plane epistemic verdict.
    pub epistemic_state: NodeEpistemicState,
}

/// Bevy-style component and subtree filter over [`ShadowEcsWorld`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EcsQuery {
    /// Every listed component must be present on matching entities.
    pub with_components: BTreeSet<NativeLabel>,
    /// None of the listed components may be present on matching entities.
    pub without_components: BTreeSet<NativeLabel>,
    /// Optional path prefix filter (`"/world/active_zone"` or `"/ui/modals"`).
    pub subtree_prefix: Option<String>,
    /// Exclude entities flagged `keep_out == true` (or under a `keep_out` ancestor).
    pub exclude_keep_out: bool,
    /// Exclude entities in [`NodeEpistemicState::NeedsRecheck`].
    pub exclude_needs_recheck: bool,
}

impl EcsQuery {
    /// Creates an unconstrained [`EcsQuery`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requires matching entities to carry `label`.
    #[must_use]
    pub fn with(mut self, label: NativeLabel) -> Self {
        self.with_components.insert(label);
        self
    }

    /// Excludes entities carrying `label`.
    #[must_use]
    pub fn without(mut self, label: NativeLabel) -> Self {
        self.without_components.insert(label);
        self
    }

    /// Restricts results to `prefix` or its slash-delimited descendants.
    #[must_use]
    pub fn under(mut self, prefix: impl Into<String>) -> Self {
        self.subtree_prefix = Some(prefix.into());
        self
    }

    /// Excludes `keep_out` entities and descendants.
    #[must_use]
    pub fn admissible_only(mut self) -> Self {
        self.exclude_keep_out = true;
        self.exclude_needs_recheck = true;
        self
    }
}

/// Deterministic, branching Shadow-ECS world instantiated from a [`GameLexiconPack`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowEcsWorld {
    /// Workspace identifier (`"w101"`, `"minecraft"`, `"dodge"`).
    pub workspace_id: String,
    /// Pack revision string.
    pub pack_revision: String,
    /// Marionette backend operating mode.
    pub process_mode: ProcessAdapterMode,
    /// Domain 1 macro lifecycle phase singleton resource.
    pub macro_phase: MacroPhase,
    /// Domain 2 spatial and temporal topology singleton resource.
    pub topology: SpaceTimeTopology,
    /// Domain 4 normalized resource pools and active objectives.
    pub economy: ObjectiveEconomyResource,
    next_id: u32,
    entities: BTreeMap<EntityId, ShadowEntityNode>,
    path_index: BTreeMap<String, EntityId>,
    archetypes: BTreeMap<String, ArchetypeBlueprint>,
    verb_bindings: BTreeMap<CapabilityVerb, Vec<String>>,
    collection_mounts: Vec<CollectionMountSpec>,
    /// Per collection mount: (timestamp of the last sync, its live instance nodes).
    collection_live: BTreeMap<String, (u64, Vec<EntityId>)>,
}

/// Serializable inspection summary produced by [`INSPECT_LEXICON_PACK`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowWorldSummary {
    /// Workspace identifier.
    pub workspace_id: String,
    /// Pack revision string.
    pub pack_revision: String,
    /// Marionette process mode.
    pub process_mode: ProcessAdapterMode,
    /// Total entity count in the instantiated skeleton tree.
    pub entity_count: usize,
    /// Count of mounted Maelstrom `Surface` UI sensors/widgets.
    pub surface_ui_mounts: usize,
    /// Count of mounted Maelstrom `Surface` action bindings.
    pub surface_action_mounts: usize,
    /// Count of mounted Marionette `Process` backend channels.
    pub process_backend_mounts: usize,
    /// Count of dual-mounted skeleton nodes observed by both `Surface` and `Process` adapters.
    pub dual_plane_node_count: usize,
    /// Count of registered game-local archetypes.
    pub archetype_count: usize,
}

fn const_label(raw: &'static str) -> Result<NativeLabel, String> {
    NativeLabel::parse(raw)
}

fn values_agree(surface: &LogicalValue, process: &LogicalValue, tol: f64) -> bool {
    match (surface, process) {
        (LogicalValue::Float(a), LogicalValue::Float(b)) => (a - b).abs() <= tol,
        (LogicalValue::Int(a), LogicalValue::Int(b)) => (*a as f64 - *b as f64).abs() <= tol,
        (LogicalValue::Float(a), LogicalValue::Int(b)) => (a - *b as f64).abs() <= tol,
        (LogicalValue::Int(a), LogicalValue::Float(b)) => (*a as f64 - b).abs() <= tol,
        (LogicalValue::Vec3(a), LogicalValue::Vec3(b)) => {
            (a[0] - b[0]).abs() <= tol && (a[1] - b[1]).abs() <= tol && (a[2] - b[2]).abs() <= tol
        }
        _ => surface == process,
    }
}

fn path_within_subtree(path: &str, prefix: &str) -> bool {
    path == prefix
        || (path.starts_with(prefix) && path.as_bytes().get(prefix.len()).copied() == Some(b'/'))
}

impl ShadowEcsWorld {
    /// Instantiates the preset skeleton tree and mounts both Maelstrom and Marionette adapters.
    pub fn from_pack(pack: &GameLexiconPack) -> Result<Self, String> {
        pack.validate()?;
        let mut world = Self {
            workspace_id: pack.workspace_id.clone(),
            pack_revision: pack.pack_revision.clone(),
            process_mode: pack.marionette_process.mode,
            macro_phase: MacroPhase::Unknown,
            topology: SpaceTimeTopology::default(),
            economy: ObjectiveEconomyResource::default(),
            next_id: 1,
            entities: BTreeMap::new(),
            path_index: BTreeMap::new(),
            archetypes: pack.archetypes.clone(),
            verb_bindings: pack.verb_bindings.clone(),
            collection_mounts: pack.marionette_process.collection_mounts.clone(),
            collection_live: BTreeMap::new(),
        };

        // Always spawn the two canonical root branches: `/world` and `/ui`.
        world.ensure_node("/world", &["reality.manifold.zone"], None)?;
        world.ensure_node("/ui", &["ui.root.viewport"], None)?;

        for preset in &pack.presets {
            world.instantiate_preset(*preset)?;
        }

        for ui in &pack.maelstrom_surface.ui_mounts {
            let Some(&id) = world.path_index.get(&ui.skeleton_path) else {
                return Err(format!(
                    "surface ui_mount '{}' targets non-existent skeleton path '{}' for declared presets",
                    ui.mount_id, ui.skeleton_path
                ));
            };
            let node = world
                .entities
                .get_mut(&id)
                .ok_or_else(|| "missing entity for indexed path".to_string())?;
            node.widget_kind = Some(ui.widget_kind);
            node.keep_out |= ui.keep_out;
            if ui.keep_out {
                node.components.insert(const_label("ui.state.keep_out")?);
            }
            for &comp in &ui.extra_components {
                node.components.insert(comp);
            }
            node.surface_mount = Some(ui.clone());
        }

        for act in &pack.maelstrom_surface.action_mounts {
            let Some(&id) = world.path_index.get(&act.target_skeleton_path) else {
                return Err(format!(
                    "surface action_mount '{}' targets non-existent skeleton path '{}'",
                    act.binding_ref, act.target_skeleton_path
                ));
            };
            let node = world
                .entities
                .get_mut(&id)
                .ok_or_else(|| "missing entity for indexed path".to_string())?;
            node.action_mounts.push(act.clone());
        }

        for b in &pack.marionette_process.backend_mounts {
            let Some(&id) = world.path_index.get(&b.skeleton_path) else {
                return Err(format!(
                    "backend_mount '{}' targets non-existent skeleton path '{}'",
                    b.mount_id, b.skeleton_path
                ));
            };
            let node = world
                .entities
                .get_mut(&id)
                .ok_or_else(|| "missing entity for indexed path".to_string())?;
            node.process_mounts.push(b.clone());
        }

        for c in &world.collection_mounts {
            if !world.path_index.contains_key(&c.parent_skeleton_path) {
                return Err(format!(
                    "collection_mount '{}' targets non-existent skeleton path '{}'",
                    c.mount_id, c.parent_skeleton_path
                ));
            }
        }

        for (arch_id, arch) in &pack.archetypes {
            if !world.path_index.contains_key(&arch.parent_skeleton_path) {
                return Err(format!(
                    "archetype '{arch_id}' parent_skeleton_path '{}' is not instantiated by declared presets",
                    arch.parent_skeleton_path
                ));
            }
        }

        Ok(world)
    }

    fn ensure_node(
        &mut self,
        path: &str,
        initial_labels: &[&'static str],
        widget_kind: Option<UiWidgetKind>,
    ) -> Result<EntityId, String> {
        if let Some(&existing) = self.path_index.get(path) {
            let node = self
                .entities
                .get_mut(&existing)
                .ok_or_else(|| "corrupt path_index".to_string())?;
            for &raw in initial_labels {
                node.components.insert(const_label(raw)?);
            }
            if node.widget_kind.is_none() {
                node.widget_kind = widget_kind;
            }
            return Ok(existing);
        }
        let depth = validate_skeleton_path(path)?;
        if self.entities.len() >= MAX_ECS_ENTITIES {
            return Err(format!(
                "ShadowEcsWorld entity cap ({MAX_ECS_ENTITIES}) exceeded at '{path}'"
            ));
        }
        let parent_id =
            if depth == 1 {
                None
            } else {
                let slash = path
                    .rfind('/')
                    .ok_or_else(|| format!("missing '/' in '{path}'"))?;
                let parent_path = &path[..slash];
                Some(*self.path_index.get(parent_path).ok_or_else(|| {
                    format!("parent path '{parent_path}' missing before '{path}'")
                })?)
            };

        let id = EntityId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let mut components = BTreeSet::new();
        for &raw in initial_labels {
            components.insert(const_label(raw)?);
        }
        let node = ShadowEntityNode {
            id,
            path: path.to_string(),
            parent: parent_id,
            children: Vec::new(),
            depth,
            archetype_origin: None,
            components,
            properties: BTreeMap::new(),
            widget_kind,
            overlay_anchor: OverlayAnchor::HeaderRibbon,
            keep_out: false,
            surface_mount: None,
            surface_reading: None,
            process_mounts: Vec::new(),
            process_reading: None,
            action_mounts: Vec::new(),
            epistemic_state: NodeEpistemicState::Unobserved,
        };
        if let Some(pid) = parent_id {
            if let Some(pnode) = self.entities.get_mut(&pid) {
                pnode.children.push(id);
            }
        }
        self.path_index.insert(path.to_string(), id);
        self.entities.insert(id, node);
        Ok(id)
    }

    fn instantiate_preset(&mut self, preset: SkeletonPreset) -> Result<(), String> {
        match preset {
            SkeletonPreset::VitalHud => {
                self.ensure_node("/ui/hud", &["ui.layer.hud"], None)?;
                self.ensure_node(
                    "/ui/hud/health",
                    &["ui.widget.bar"],
                    Some(UiWidgetKind::Bar),
                )?;
                self.ensure_node(
                    "/ui/hud/secondary",
                    &["ui.widget.bar"],
                    Some(UiWidgetKind::Bar),
                )?;
                self.ensure_node(
                    "/ui/hud/stamina",
                    &["ui.widget.bar"],
                    Some(UiWidgetKind::Bar),
                )?;
                self.ensure_node("/ui/prompts", &["ui.layer.prompts"], None)?;
                self.ensure_node(
                    "/ui/prompts/interact",
                    &["ui.widget.prompt"],
                    Some(UiWidgetKind::Prompt),
                )?;
                self.ensure_node(
                    "/ui/prompts/objective",
                    &["ui.widget.label"],
                    Some(UiWidgetKind::Label),
                )?;
            }
            SkeletonPreset::ModalSlotInventory => {
                self.ensure_node("/ui/modals", &["ui.layer.modals"], None)?;
                self.ensure_node("/ui/modals/primary_window", &["ui.layer.modals"], None)?;
                self.ensure_node(
                    "/ui/modals/primary_window/tabs",
                    &["ui.widget.list"],
                    Some(UiWidgetKind::List),
                )?;
                self.ensure_node(
                    "/ui/modals/primary_window/slot_grid",
                    &["ui.widget.grid"],
                    Some(UiWidgetKind::Slot),
                )?;
                self.ensure_node(
                    "/ui/modals/confirm_dialog",
                    &["ui.widget.prompt"],
                    Some(UiWidgetKind::Prompt),
                )?;
            }
            SkeletonPreset::Spatial3dZone => {
                self.ensure_node("/world/active_zone", &["reality.manifold.zone"], None)?;
                self.ensure_node(
                    "/world/active_zone/player",
                    &["reality.entity.player"],
                    None,
                )?;
                self.ensure_node("/world/active_zone/occupants", &[], None)?;
                self.ensure_node(
                    "/world/active_zone/affordances",
                    &["reality.affordance.interactable"],
                    None,
                )?;
                self.ensure_node(
                    "/world/active_zone/connectors",
                    &["reality.connector.portal"],
                    None,
                )?;
                self.ensure_node("/world/active_zone/hazards", &["reality.hazard.aoe"], None)?;
            }
            SkeletonPreset::TurnTacticalArena => {
                self.ensure_node("/world/active_zone", &["reality.manifold.zone"], None)?;
                self.ensure_node(
                    "/world/active_zone/duel_arena",
                    &["reality.manifold.zone"],
                    None,
                )?;
                self.ensure_node(
                    "/world/active_zone/duel_arena/allies",
                    &["reality.entity.ally"],
                    None,
                )?;
                self.ensure_node(
                    "/world/active_zone/duel_arena/hostiles",
                    &["reality.entity.hostile"],
                    None,
                )?;
                self.ensure_node("/ui/arena", &["ui.layer.arena"], None)?;
                self.ensure_node(
                    "/ui/arena/planning_banner",
                    &["ui.widget.prompt"],
                    Some(UiWidgetKind::Prompt),
                )?;
                self.ensure_node(
                    "/ui/arena/hand_tray",
                    &["ui.widget.grid"],
                    Some(UiWidgetKind::Slot),
                )?;
                // Round number and the points a side spends per turn (W101 pips are one game's
                // words for these).
                self.ensure_node(
                    "/ui/arena/round_counter",
                    &["ui.widget.label"],
                    Some(UiWidgetKind::Label),
                )?;
                self.ensure_node(
                    "/ui/arena/action_points",
                    &["ui.widget.bar"],
                    Some(UiWidgetKind::Bar),
                )?;
            }
            SkeletonPreset::ContinuousSurvivalHotbar => {
                self.ensure_node("/ui/hud", &["ui.layer.hud"], None)?;
                self.ensure_node(
                    "/ui/hud/hotbar",
                    &["ui.widget.grid"],
                    Some(UiWidgetKind::Slot),
                )?;
                self.ensure_node(
                    "/ui/hud/crosshair",
                    &["ui.widget.label"],
                    Some(UiWidgetKind::Label),
                )?;
                self.ensure_node("/world/active_zone", &["reality.manifold.zone"], None)?;
                self.ensure_node(
                    "/world/active_zone/voxel_focus",
                    &["reality.affordance.interactable"],
                    None,
                )?;
            }
            SkeletonPreset::Reflex2dArena => {
                self.ensure_node("/world/arena_2d", &["reality.manifold.arena_2d"], None)?;
                self.ensure_node("/world/arena_2d/avatar", &["reality.entity.player"], None)?;
                self.ensure_node(
                    "/world/arena_2d/hazards",
                    &["reality.hazard.projectile"],
                    None,
                )?;
                self.ensure_node("/ui/hud", &["ui.layer.hud"], None)?;
                self.ensure_node(
                    "/ui/hud/score",
                    &["ui.widget.label"],
                    Some(UiWidgetKind::Label),
                )?;
            }
            SkeletonPreset::MinigamePanel => {
                self.ensure_node("/ui/minigame", &["ui.layer.minigame"], None)?;
                self.ensure_node("/ui/minigame/board", &["ui.widget.grid"], None)?;
                self.ensure_node(
                    "/ui/minigame/prompt_banner",
                    &["ui.widget.prompt"],
                    Some(UiWidgetKind::Prompt),
                )?;
                self.ensure_node(
                    "/ui/minigame/reward_area",
                    &["ui.widget.label"],
                    Some(UiWidgetKind::Label),
                )?;
                self.ensure_node(
                    "/ui/minigame/exit",
                    &["ui.widget.button"],
                    Some(UiWidgetKind::Button),
                )?;
            }
            SkeletonPreset::ResourcePools => {
                self.ensure_node("/ui/hud", &["ui.layer.hud"], None)?;
                self.ensure_node("/ui/hud/resources", &["ui.widget.list"], None)?;
                // `energy` and `currency` hold amounts (`obs.res.amount`), the others ratios.
                for pool in ["defence", "progression", "special", "energy", "currency"] {
                    self.ensure_node(
                        &format!("/ui/hud/resources/{pool}"),
                        &["ui.widget.bar"],
                        Some(UiWidgetKind::Bar),
                    )?;
                }
            }
            SkeletonPreset::SessionSelect => {
                self.ensure_node("/ui/session_select", &["ui.layer.session_select"], None)?;
                self.ensure_node(
                    "/ui/session_select/slots",
                    &["ui.widget.list"],
                    Some(UiWidgetKind::List),
                )?;
                self.ensure_node(
                    "/ui/session_select/confirm",
                    &["ui.widget.button"],
                    Some(UiWidgetKind::Button),
                )?;
            }
        }
        Ok(())
    }

    /// Spawns a branching game-local [`ArchetypeBlueprint`] (plus all nested `children`) into the ECS tree.
    pub fn spawn_archetype(
        &mut self,
        archetype_id: &str,
        instance_tag: &str,
    ) -> Result<EntityId, String> {
        if instance_tag.is_empty()
            || !instance_tag
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(format!("invalid instance_tag '{instance_tag}'"));
        }
        let blueprint = self
            .archetypes
            .get(archetype_id)
            .cloned()
            .ok_or_else(|| format!("unknown archetype '{archetype_id}'"))?;
        let root_path = format!(
            "{}/{}#{}",
            blueprint.parent_skeleton_path, archetype_id, instance_tag
        );
        if self.path_index.contains_key(&root_path) {
            return Err(format!("entity path '{root_path}' already exists"));
        }
        let root_id = self.ensure_node(&root_path, &[], blueprint.widget_kind)?;
        {
            let node = self
                .entities
                .get_mut(&root_id)
                .ok_or_else(|| "missing spawned archetype node".to_string())?;
            node.archetype_origin = Some(archetype_id.to_string());
            node.keep_out = blueprint.keep_out;
            if blueprint.keep_out {
                node.components.insert(const_label("ui.state.keep_out")?);
            }
            for comp in &blueprint.components {
                node.components.insert(*comp);
            }
            for (k, v) in &blueprint.properties {
                node.properties.insert(*k, v.clone());
            }
        }
        for child in &blueprint.children {
            self.spawn_child_recursive(archetype_id, &root_path, child)?;
        }
        Ok(root_id)
    }

    fn spawn_child_recursive(
        &mut self,
        archetype_id: &str,
        parent_path: &str,
        child: &ArchetypeChildBlueprint,
    ) -> Result<EntityId, String> {
        let child_path = format!("{parent_path}/{}", child.segment);
        let id = self.ensure_node(&child_path, &[], child.widget_kind)?;
        {
            let node = self
                .entities
                .get_mut(&id)
                .ok_or_else(|| "missing spawned child node".to_string())?;
            node.archetype_origin = Some(archetype_id.to_string());
            node.keep_out = child.keep_out;
            if child.keep_out {
                node.components.insert(const_label("ui.state.keep_out")?);
            }
            for comp in &child.components {
                node.components.insert(*comp);
            }
            for (k, v) in &child.properties {
                node.properties.insert(*k, v.clone());
            }
        }
        for grand in &child.children {
            self.spawn_child_recursive(archetype_id, &child_path, grand)?;
        }
        Ok(id)
    }

    /// Borrows an entity by [`EntityId`].
    #[must_use]
    pub fn entity(&self, id: EntityId) -> Option<&ShadowEntityNode> {
        self.entities.get(&id)
    }

    /// Borrows an entity by its canonical slash-delimited tree path.
    #[must_use]
    pub fn entity_by_path(&self, path: &str) -> Option<&ShadowEntityNode> {
        let id = self.path_index.get(path)?;
        self.entities.get(id)
    }

    /// Total number of entities currently in this [`ShadowEcsWorld`].
    #[must_use]
    pub fn entity_count(&self) -> usize {
        self.entities.len()
    }

    /// Resolves the bound manifest capabilities declared for `verb`, failing closed when unbound.
    pub fn resolve_verb_bindings(&self, verb: CapabilityVerb) -> Result<&[String], String> {
        self.verb_bindings
            .get(&verb)
            .map(Vec::as_slice)
            .ok_or_else(|| {
                format!(
                    "unbound CapabilityVerb::{verb:?} in workspace '{}'",
                    self.workspace_id
                )
            })
    }

    /// Produces a compact structural summary of the instantiated skeleton and dual-plane mounts.
    #[must_use]
    pub fn summary(&self) -> ShadowWorldSummary {
        let mut surface_ui_mounts = 0usize;
        let mut surface_action_mounts = 0usize;
        let mut process_backend_mounts = 0usize;
        let mut dual_plane_node_count = 0usize;
        for node in self.entities.values() {
            if node.surface_mount.is_some() {
                surface_ui_mounts += 1;
            }
            surface_action_mounts += node.action_mounts.len();
            process_backend_mounts += node.process_mounts.len();
            if node.surface_mount.is_some() && !node.process_mounts.is_empty() {
                dual_plane_node_count += 1;
            }
        }
        ShadowWorldSummary {
            workspace_id: self.workspace_id.clone(),
            pack_revision: self.pack_revision.clone(),
            process_mode: self.process_mode,
            entity_count: self.entities.len(),
            surface_ui_mounts,
            surface_action_mounts,
            process_backend_mounts,
            dual_plane_node_count,
            archetype_count: self.archetypes.len(),
        }
    }

    /// Ingests one validated [`Observation`] from either Maelstrom (`Surface`) or Marionette (`Process`),
    /// routing it to all matching adapter mounts and enforcing monotonic per-node timestamps.
    pub fn ingest_observation(&mut self, obs: &Observation) -> Result<usize, String> {
        obs.validate()?;
        let key_str = obs.key.as_str();
        let mut matched = 0usize;

        for node in self.entities.values_mut() {
            match obs.plane {
                AttachmentPlane::Surface => {
                    let Some(mount) = &node.surface_mount else {
                        continue;
                    };
                    let key_matches = mount.mount_id == key_str
                        || mount.sensor_ref.as_deref() == Some(key_str)
                        || mount.obs_label.map(NativeLabel::as_str) == Some(key_str);
                    if !key_matches {
                        continue;
                    }
                    if let Some(prev) = &node.surface_reading {
                        if obs.timestamp_ns < prev.timestamp_ns {
                            return Err(format!(
                                "backward surface timestamp on '{}': {} < {}",
                                node.path, obs.timestamp_ns, prev.timestamp_ns
                            ));
                        }
                    }
                    node.surface_reading = Some(PlaneSample {
                        source_key: obs.key.clone(),
                        value: obs.value.clone(),
                        timestamp_ns: obs.timestamp_ns,
                    });
                    if matches!(obs.value, LogicalValue::Bool(true))
                        || matches!(&obs.value, LogicalValue::Text(s) if !s.is_empty())
                    {
                        node.components.insert(const_label("ui.state.visible")?);
                    }
                    matched += 1;
                }
                AttachmentPlane::Process => {
                    let mount_matches = node.process_mounts.iter().any(|m| {
                        m.observation_key == obs.key
                            || m.mount_id == key_str
                            || m.backend_label.as_str() == key_str
                    });
                    if !mount_matches {
                        continue;
                    }
                    if let Some(prev) = &node.process_reading {
                        if obs.timestamp_ns < prev.timestamp_ns {
                            return Err(format!(
                                "backward process timestamp on '{}': {} < {}",
                                node.path, obs.timestamp_ns, prev.timestamp_ns
                            ));
                        }
                    }
                    node.process_reading = Some(PlaneSample {
                        source_key: obs.key.clone(),
                        value: obs.value.clone(),
                        timestamp_ns: obs.timestamp_ns,
                    });
                    if matches!(obs.value, LogicalValue::Bool(true)) {
                        node.components.insert(const_label("ui.state.visible")?);
                    }
                    matched += 1;
                }
            }
        }
        Ok(matched)
    }

    /// Reconciles `Surface` and `Process` readings across every skeleton node within `max_age_ns`.
    pub fn reconcile_planes(&mut self, now_ns: u64, max_age_ns: u64) {
        for node in self.entities.values_mut() {
            let surf_fresh = node
                .surface_reading
                .as_ref()
                .filter(|s| now_ns.saturating_sub(s.timestamp_ns) <= max_age_ns);
            let proc_fresh = node
                .process_reading
                .as_ref()
                .filter(|p| now_ns.saturating_sub(p.timestamp_ns) <= max_age_ns);

            node.epistemic_state = match (surf_fresh, proc_fresh) {
                (None, None) => NodeEpistemicState::Unobserved,
                (Some(s), None) => NodeEpistemicState::SinglePlane {
                    plane: AttachmentPlane::Surface,
                    value: s.value.clone(),
                },
                (None, Some(p)) => NodeEpistemicState::SinglePlane {
                    plane: AttachmentPlane::Process,
                    value: p.value.clone(),
                },
                (Some(s), Some(p)) => {
                    let tol = node
                        .process_mounts
                        .iter()
                        .find_map(|m| m.agreement_tolerance)
                        .unwrap_or(0.05);
                    if values_agree(&s.value, &p.value, tol) {
                        NodeEpistemicState::Confirmed {
                            value: p.value.clone(),
                        }
                    } else {
                        NodeEpistemicState::NeedsRecheck {
                            reason: format!(
                                "surface/process disagreement on '{}' exceeds tolerance {tol}",
                                node.path
                            ),
                            surface_value: s.value.clone(),
                            process_value: p.value.clone(),
                        }
                    }
                }
            };
        }
    }

    fn has_keep_out_ancestor(&self, mut id: EntityId) -> bool {
        while let Some(node) = self.entities.get(&id) {
            if node.keep_out {
                return true;
            }
            match node.parent {
                Some(parent) => id = parent,
                None => break,
            }
        }
        false
    }

    fn has_recheck_ancestor(&self, mut id: EntityId) -> bool {
        while let Some(node) = self.entities.get(&id) {
            if matches!(
                node.epistemic_state,
                NodeEpistemicState::NeedsRecheck { .. }
            ) {
                return true;
            }
            match node.parent {
                Some(parent) => id = parent,
                None => break,
            }
        }
        false
    }

    /// Verifies that mutating actuation on `skeleton_path` is not blocked by `keep_out` or `NeedsRecheck`.
    pub fn check_mutation_admissible(&self, skeleton_path: &str) -> Result<(), String> {
        let Some(&id) = self.path_index.get(skeleton_path) else {
            return Err(format!("unknown skeleton path '{skeleton_path}'"));
        };
        if self.has_keep_out_ancestor(id) {
            return Err(format!(
                "mutation vetoed: '{skeleton_path}' is inside a keep_out subtree"
            ));
        }
        if self.has_recheck_ancestor(id) {
            return Err(format!(
                "mutation vetoed: '{skeleton_path}' has unresolved dual-plane NeedsRecheck state"
            ));
        }
        Ok(())
    }

    /// Executes a deterministic Bevy-style [`EcsQuery`] over the world's entity hierarchy.
    #[must_use]
    pub fn query(&self, q: &EcsQuery) -> Vec<&ShadowEntityNode> {
        let mut out = Vec::new();
        for node in self.entities.values() {
            if let Some(prefix) = &q.subtree_prefix {
                if !path_within_subtree(&node.path, prefix) {
                    continue;
                }
            }
            if !q
                .with_components
                .iter()
                .all(|c| node.components.contains(c))
            {
                continue;
            }
            if q.without_components
                .iter()
                .any(|c| node.components.contains(c))
            {
                continue;
            }
            if q.exclude_keep_out && self.has_keep_out_ancestor(node.id) {
                continue;
            }
            if q.exclude_needs_recheck && self.has_recheck_ancestor(node.id) {
                continue;
            }
            out.push(node);
        }
        out
    }

    fn authoritative_float(&self, path: &str) -> Option<f64> {
        let node = self.entity_by_path(path)?;
        match &node.epistemic_state {
            NodeEpistemicState::Confirmed {
                value: LogicalValue::Float(v),
            }
            | NodeEpistemicState::SinglePlane {
                value: LogicalValue::Float(v),
                ..
            } => Some(*v),
            _ => None,
        }
    }

    fn authoritative_flag(&self, path: &str) -> bool {
        let Some(node) = self.entity_by_path(path) else {
            return false;
        };
        match &node.epistemic_state {
            NodeEpistemicState::Confirmed { value }
            | NodeEpistemicState::SinglePlane { value, .. } => match value {
                LogicalValue::Bool(b) => *b,
                LogicalValue::Text(s) => !s.trim().is_empty(),
                LogicalValue::Int(v) => *v > 0,
                _ => false,
            },
            _ => false,
        }
    }

    /// Projects reconciled vital, prompt, modal, and arena nodes into [`CoreTelemetrySnapshot`] (`tag_db.rs`).
    #[must_use]
    pub fn project_telemetry(&self, is_focused: bool) -> CoreTelemetrySnapshot {
        let hostile_label = NativeLabel::parse("reality.entity.hostile").ok();
        let hazard_label = NativeLabel::parse("reality.hazard.projectile").ok();
        let hazard_aoe = NativeLabel::parse("reality.hazard.aoe").ok();
        let mut hazard_count = 0usize;
        for node in self.entities.values() {
            if node.archetype_origin.is_some() {
                let is_threat = hostile_label.is_some_and(|l| node.components.contains(&l))
                    || hazard_label.is_some_and(|l| node.components.contains(&l))
                    || hazard_aoe.is_some_and(|l| node.components.contains(&l));
                if is_threat {
                    hazard_count = hazard_count.saturating_add(1);
                }
            }
        }
        CoreTelemetrySnapshot {
            health_ratio: self.authoritative_float("/ui/hud/health"),
            mana_ratio: self.authoritative_float("/ui/hud/secondary"),
            in_combat: self.authoritative_flag("/world/active_zone/duel_arena")
                || self.authoritative_flag("/ui/arena/planning_banner"),
            is_loading: false,
            is_focused,
            in_dialogue: self.authoritative_flag("/ui/modals/confirm_dialog"),
            interact_prompt: self.authoritative_flag("/ui/prompts/interact"),
            hazard_count,
            is_arrived: false,
        }
    }

    /// Projects visible `/ui` subtree nodes into a game-neutral [`NormalizedScreenState`].
    #[must_use]
    pub fn project_screen_state(&self, screen_id: &str) -> NormalizedScreenState {
        let Ok(visible_flag) = const_label("ui.state.visible") else {
            return NormalizedScreenState {
                screen_id: screen_id.to_string(),
                modal_stack: Vec::new(),
                focus_owner: None,
                widgets: Vec::new(),
                is_unknown: true,
            };
        };
        let mut widgets = Vec::new();
        let mut modal_stack = Vec::new();
        for node in self.entities.values() {
            if !path_within_subtree(&node.path, "/ui") {
                continue;
            }
            let is_visible = node.components.contains(&visible_flag)
                || matches!(
                    node.epistemic_state,
                    NodeEpistemicState::Confirmed { .. } | NodeEpistemicState::SinglePlane { .. }
                );
            if !is_visible {
                continue;
            }
            if path_within_subtree(&node.path, "/ui/modals/") && node.depth == 3 {
                modal_stack.push(node.path.clone());
            }
            if let Some(kind) = node.widget_kind {
                let text = match &node.epistemic_state {
                    NodeEpistemicState::Confirmed {
                        value: LogicalValue::Text(s),
                    }
                    | NodeEpistemicState::SinglePlane {
                        value: LogicalValue::Text(s),
                        ..
                    } => Some(s.clone()),
                    _ => None,
                };
                widgets.push(UiWidgetDescriptor {
                    widget_id: node.path.clone(),
                    kind,
                    normalized_text: text,
                    interactive: !node.keep_out
                        && matches!(
                            kind,
                            UiWidgetKind::Button | UiWidgetKind::Slot | UiWidgetKind::Prompt
                        ),
                });
            }
        }
        NormalizedScreenState {
            screen_id: screen_id.to_string(),
            modal_stack,
            focus_owner: None,
            is_unknown: widgets.is_empty(),
            widgets,
        }
    }

    /// Sets an [`OverlayAnchor`] on an entity by path (used by Maelstrom ROI/UIA alignment or 3D projection).
    pub fn set_overlay_anchor(&mut self, path: &str, anchor: OverlayAnchor) -> Result<(), String> {
        let Some(&id) = self.path_index.get(path) else {
            return Err(format!("unknown skeleton path '{path}'"));
        };
        if let Some(node) = self.entities.get_mut(&id) {
            node.overlay_anchor = anchor;
        }
        Ok(())
    }

    /// Refreshes Domain 4 [`PoolKind::Health`], [`PoolKind::Secondary`], and [`PoolKind::Stamina`]
    /// ratios from reconciled `/ui/hud/*` nodes without clobbering existing `reserved_floor`s.
    pub fn sync_economy_from_hud(&mut self) {
        let mappings = [
            ("/ui/hud/health", PoolKind::Health),
            ("/ui/hud/secondary", PoolKind::Secondary),
            ("/ui/hud/stamina", PoolKind::Stamina),
        ];
        for (path, kind) in mappings {
            if let Some(ratio) = self.authoritative_float(path) {
                let clamped = ratio.clamp(0.0, 1.0);
                let entry = self.economy.pools.entry(kind).or_insert(ResourcePool {
                    kind,
                    current: clamped * 100.0,
                    max: 100.0,
                    ratio: clamped,
                    reserved_floor: 0.0,
                });
                entry.ratio = clamped;
                entry.current = entry.max * clamped;
            }
        }
    }

    fn pool_can_afford(&self, pool: Option<PoolKind>, cost: f64) -> bool {
        let Some(kind) = pool else {
            return true;
        };
        let Some(entry) = self.economy.pools.get(&kind) else {
            return false;
        };
        entry.current - cost >= entry.reserved_floor
    }

    /// Domain 5 adapter synthesis: evaluates Domains 1–4 + `Entities/UI` and emits only currently
    /// legal, affordable, non-`keep_out`, epistemically healthy [`LegalAffordance`]s.
    #[must_use]
    pub fn synthesize_affordances(&self) -> Vec<LegalAffordance> {
        let mut out = Vec::new();
        let mut next_mark: u16 = 1;
        let mut push_affordance = |mut aff: LegalAffordance| {
            if out.len() < RW_PROPOSAL_SLOTS {
                aff.mark_id = next_mark;
                next_mark = next_mark.saturating_add(1);
                out.push(aff);
            }
        };

        // Always keep a zero-input HoldSafe affordance available; return ONLY HoldSafe when blocked.
        let collapsed = matches!(self.macro_phase, MacroPhase::Loading | MacroPhase::Unknown)
            || matches!(
                self.topology.time,
                TimeModel::TurnBasedWaiting | TimeModel::Paused | TimeModel::Unknown
            );
        if collapsed {
            push_affordance(LegalAffordance {
                mark_id: 1,
                action: AffordanceAction::HoldSafe,
                target_entity: None,
                target_path: "/world".into(),
                cost_pool: None,
                cost_amount: 0.0,
                binding_ref: None,
                overlay_anchor: OverlayAnchor::HeaderRibbon,
                category_tag: "HoldSafe".into(),
            });
            return out;
        }

        match &self.macro_phase {
            MacroPhase::ActiveDialogue => {
                if let Some(node) = self.entity_by_path("/ui/modals/confirm_dialog") {
                    if !self.has_keep_out_ancestor(node.id) && !self.has_recheck_ancestor(node.id) {
                        let bind = node
                            .action_mounts
                            .iter()
                            .find(|m| m.act_label.as_str() == "act.communicate.advance_dialogue")
                            .map(|m| m.binding_ref.clone());
                        if let Some(binding_ref) = bind {
                            push_affordance(LegalAffordance {
                                mark_id: 0,
                                action: AffordanceAction::AdvanceDialogue,
                                target_entity: Some(node.id),
                                target_path: node.path.clone(),
                                cost_pool: None,
                                cost_amount: 0.0,
                                binding_ref: Some(binding_ref),
                                overlay_anchor: node.overlay_anchor,
                                category_tag: "Dialogue.Advance".into(),
                            });
                        }
                    }
                }
            }
            MacroPhase::ActiveModal { .. } => {
                if let Some(node) = self.entity_by_path("/ui/modals/primary_window") {
                    if !self.has_keep_out_ancestor(node.id) && !self.has_recheck_ancestor(node.id) {
                        if let Some(m) = node
                            .action_mounts
                            .iter()
                            .find(|m| m.act_label.as_str() == "act.communicate.dismiss_modal")
                        {
                            push_affordance(LegalAffordance {
                                mark_id: 0,
                                action: AffordanceAction::DismissModal,
                                target_entity: Some(node.id),
                                target_path: node.path.clone(),
                                cost_pool: None,
                                cost_amount: 0.0,
                                binding_ref: Some(m.binding_ref.clone()),
                                overlay_anchor: node.overlay_anchor,
                                category_tag: "Modal.Dismiss".into(),
                            });
                        }
                    }
                }
            }
            MacroPhase::ActiveCombatTurnBased => {
                // Expose SelectTarget / ExecuteAbility for each non-keep_out hostile in `/world/active_zone/duel_arena/hostiles`.
                if let Ok(hostile_lbl) = const_label("reality.entity.hostile") {
                    for node in self.query(
                        &EcsQuery::new()
                            .with(hostile_lbl)
                            .under("/world/active_zone/duel_arena/hostiles")
                            .admissible_only(),
                    ) {
                        if node.archetype_origin.is_some()
                            && self.pool_can_afford(Some(PoolKind::Secondary), 1.0)
                        {
                            let bind = self
                                .entity_by_path("/ui/prompts/interact")
                                .and_then(|p| p.action_mounts.first())
                                .map(|m| m.binding_ref.clone())
                                .or_else(|| {
                                    self.verb_bindings
                                        .get(&CapabilityVerb::Manipulate)
                                        .and_then(|v| v.first().cloned())
                                });
                            push_affordance(LegalAffordance {
                                mark_id: 0,
                                action: AffordanceAction::ExecuteAbility {
                                    ability_id: "primary_card".into(),
                                },
                                target_entity: Some(node.id),
                                target_path: node.path.clone(),
                                cost_pool: Some(PoolKind::Secondary),
                                cost_amount: 1.0,
                                binding_ref: bind,
                                overlay_anchor: node.overlay_anchor,
                                category_tag: "Ability.Offensive".into(),
                            });
                        }
                    }
                }
                push_affordance(LegalAffordance {
                    mark_id: 0,
                    action: AffordanceAction::PassTurn,
                    target_entity: None,
                    target_path: "/ui/arena/hand_tray".into(),
                    cost_pool: None,
                    cost_amount: 0.0,
                    binding_ref: self
                        .verb_bindings
                        .get(&CapabilityVerb::Communicate)
                        .and_then(|v| v.first().cloned()),
                    overlay_anchor: OverlayAnchor::HeaderRibbon,
                    category_tag: "Combat.Pass".into(),
                });
            }
            MacroPhase::ActiveExploration
            | MacroPhase::ActiveCombatRealTime
            | MacroPhase::ActiveMinigame => {
                // 1. Ready interaction prompt -> InteractTarget (if admissible).
                if self.authoritative_flag("/ui/prompts/interact") {
                    if let Some(pnode) = self.entity_by_path("/ui/prompts/interact") {
                        if !self.has_keep_out_ancestor(pnode.id)
                            && !self.has_recheck_ancestor(pnode.id)
                        {
                            let bind = pnode
                                .action_mounts
                                .iter()
                                .find(|m| m.act_label.as_str() == "act.manipulate.interact")
                                .map(|m| m.binding_ref.clone())
                                .or_else(|| {
                                    self.verb_bindings
                                        .get(&CapabilityVerb::Manipulate)
                                        .and_then(|v| v.first().cloned())
                                });
                            if let Some(binding_ref) = bind {
                                push_affordance(LegalAffordance {
                                    mark_id: 0,
                                    action: AffordanceAction::InteractTarget,
                                    target_entity: Some(pnode.id),
                                    target_path: pnode.path.clone(),
                                    cost_pool: None,
                                    cost_amount: 0.0,
                                    binding_ref: Some(binding_ref),
                                    overlay_anchor: pnode.overlay_anchor,
                                    category_tag: "Interact".into(),
                                });
                            }
                        }
                    }
                }

                // 2. Movement affordances from `/world/active_zone/player` or `/world/arena_2d/avatar`.
                for move_path in ["/world/active_zone/player", "/world/arena_2d/avatar"] {
                    if let Some(mnode) = self.entity_by_path(move_path) {
                        if self.has_keep_out_ancestor(mnode.id)
                            || self.has_recheck_ancestor(mnode.id)
                        {
                            continue;
                        }
                        for act in &mnode.action_mounts {
                            let vec_opt = match act.act_label.as_str() {
                                "act.navigate.forward" | "act.navigate.move_up" => {
                                    Some((0.0f32, 1.0f32))
                                }
                                "act.navigate.backward" | "act.navigate.move_down" => {
                                    Some((0.0, -1.0))
                                }
                                "act.navigate.strafe_left" => Some((-1.0, 0.0)),
                                "act.navigate.strafe_right" => Some((1.0, 0.0)),
                                _ => None,
                            };
                            if let Some((dx, dy)) = vec_opt {
                                push_affordance(LegalAffordance {
                                    mark_id: 0,
                                    action: AffordanceAction::MoveVector { dx, dy },
                                    target_entity: Some(mnode.id),
                                    target_path: mnode.path.clone(),
                                    cost_pool: None,
                                    cost_amount: 0.0,
                                    binding_ref: Some(act.binding_ref.clone()),
                                    overlay_anchor: mnode.overlay_anchor,
                                    category_tag: "Move".into(),
                                });
                            }
                        }
                    }
                }
            }
            MacroPhase::TitleMenu
            | MacroPhase::CharacterOrWorldSelect
            | MacroPhase::Loading
            | MacroPhase::Unknown => {}
        }

        // Always append a final HoldSafe fallback if room remains.
        push_affordance(LegalAffordance {
            mark_id: 0,
            action: AffordanceAction::HoldSafe,
            target_entity: None,
            target_path: "/world".into(),
            cost_pool: None,
            cost_amount: 0.0,
            binding_ref: None,
            overlay_anchor: OverlayAnchor::HeaderRibbon,
            category_tag: "HoldSafe".into(),
        });
        out
    }

    /// Maelstrom Surface Adapter lowering: translates an [`AbstractIntent`] chosen by
    /// [`EmulatorBrain`] into a bounded [`Command`] for `GameInputLease`.
    pub fn lower_intent_to_command(
        &self,
        intent: &AbstractIntent,
        affordances: &[LegalAffordance],
    ) -> Result<Command, String> {
        let Some(aff) = affordances.iter().find(|a| a.mark_id == intent.mark_id) else {
            return Err(format!("unknown affordance mark_id A{}", intent.mark_id));
        };
        if matches!(aff.action, AffordanceAction::HoldSafe) {
            return Ok(Command {
                target: LogicalKey::new("act.hold_safe")?,
                action: CommandAction::InspectOnly,
                payload: None,
            });
        }
        if let Some(eid) = aff.target_entity {
            if self.has_keep_out_ancestor(eid) {
                return Err(format!(
                    "lowering vetoed: '{}' is keep_out",
                    aff.target_path
                ));
            }
            if self.has_recheck_ancestor(eid) {
                return Err(format!(
                    "lowering vetoed: '{}' is NeedsRecheck",
                    aff.target_path
                ));
            }
        }
        let bind_ref = aff
            .binding_ref
            .as_deref()
            .ok_or_else(|| format!("affordance A{} has no binding_ref", aff.mark_id))?;

        let mut logical_act: Option<NativeLabel> = None;
        for node in self.entities.values() {
            if let Some(m) = node
                .action_mounts
                .iter()
                .find(|m| m.binding_ref == bind_ref)
            {
                logical_act = Some(m.act_label);
                break;
            }
        }
        let target_key = match logical_act {
            Some(lbl) => lbl.to_logical_key()?,
            None => LogicalKey::new("act.manipulate.interact")?,
        };
        let action = match &aff.action {
            AffordanceAction::MoveVector { .. } => CommandAction::HoldKey {
                key_token: bind_ref.to_string(),
                duration_ms: 150,
            },
            AffordanceAction::ExecuteAbility { .. } | AffordanceAction::SelectTarget => {
                match aff.overlay_anchor {
                    OverlayAnchor::ScreenRect { .. } | OverlayAnchor::WorldProjected { .. } => {
                        CommandAction::Click
                    }
                    OverlayAnchor::HeaderRibbon => CommandAction::TapKey {
                        key_token: bind_ref.to_string(),
                    },
                }
            }
            AffordanceAction::InteractTarget
            | AffordanceAction::AdvanceDialogue
            | AffordanceAction::DismissModal
            | AffordanceAction::OpenInventory
            | AffordanceAction::PassTurn => CommandAction::TapKey {
                key_token: bind_ref.to_string(),
            },
            AffordanceAction::HoldSafe => CommandAction::InspectOnly,
        };
        let cmd = Command {
            target: target_key,
            action,
            payload: None,
        };
        cmd.validate()?;
        Ok(cmd)
    }

    /// hot_path
    ///
    /// Zero-pixel projection of Domains 1–5 directly into [`MultiRadixStateFrame`]'s 4
    /// `SpatialCanvasZone` bands (`0` heap allocations).
    pub fn project_to_multiradix(
        &self,
        tick_seq: u64,
        affordances: &[LegalAffordance],
        frame: &mut MultiRadixStateFrame,
    ) {
        let mut w = frame.truth_writer();
        w.begin_tick(tick_seq);

        // Band 0 (rows 0..16): Hypervisor / MacroPhase / SpaceTime / Economy vitals.
        w.write_ro_cell(0, 0, self.macro_phase.to_code());
        w.write_ro_cell(1, 0, self.topology.space as u16);
        w.write_ro_cell(2, 0, self.topology.time as u16);
        let hp_permille = self
            .economy
            .pools
            .get(&PoolKind::Health)
            .map_or(u16::MAX, |p| (p.ratio.clamp(0.0, 1.0) * 1000.0) as u16);
        let sec_permille = self
            .economy
            .pools
            .get(&PoolKind::Secondary)
            .map_or(u16::MAX, |p| (p.ratio.clamp(0.0, 1.0) * 1000.0) as u16);
        let stam_permille = self
            .economy
            .pools
            .get(&PoolKind::Stamina)
            .map_or(u16::MAX, |p| (p.ratio.clamp(0.0, 1.0) * 1000.0) as u16);
        w.write_ro_cell(3, 0, hp_permille);
        w.write_ro_cell(4, 0, sec_permille);
        w.write_ro_cell(5, 0, stam_permille);
        w.write_ro_cell(
            6,
            0,
            self.economy.objectives.len().min(u16::MAX as usize) as u16,
        );

        // Band 1 (rows 16..32) & Band 2 (rows 32..48): World & UI epistemic health counts.
        let mut world_entities = 0u16;
        let mut ui_confirmed = 0u16;
        let mut recheck_count = 0u16;
        let mut keep_out_count = 0u16;
        for node in self.entities.values() {
            if node.path.starts_with("/world") {
                world_entities = world_entities.saturating_add(1);
            } else if node.path.starts_with("/ui")
                && matches!(node.epistemic_state, NodeEpistemicState::Confirmed { .. })
            {
                ui_confirmed = ui_confirmed.saturating_add(1);
            }
            if matches!(
                node.epistemic_state,
                NodeEpistemicState::NeedsRecheck { .. }
            ) {
                recheck_count = recheck_count.saturating_add(1);
            }
            if node.keep_out {
                keep_out_count = keep_out_count.saturating_add(1);
            }
        }
        w.write_ro_cell(0, 16, world_entities);
        w.write_ro_cell(1, 16, recheck_count);
        w.write_ro_cell(0, 32, ui_confirmed);
        w.write_ro_cell(1, 32, keep_out_count);

        // Band 3 (rows 48..64): Vetted Domain 5 LegalAffordance table (up to 64 slots).
        let aff_len = affordances.len().min(RW_PROPOSAL_SLOTS);
        w.write_ro_cell(0, 48, aff_len as u16);
        for (idx, aff) in affordances.iter().take(RW_PROPOSAL_SLOTS).enumerate() {
            let packed = ((aff.mark_id & 0xFF) << 8) | (aff.action.code() & 0xFF);
            w.write_ro_cell(idx % GRID_SIDE, 49 + (idx / GRID_SIDE), packed);
        }
    }

    /// Builds a `64×64` [`TernaryBitPlane64x64`] (`+1` affordances, `-1` hostiles/hazards/`keep_out`).
    #[must_use]
    pub fn build_ternary_occupancy_plane(&self) -> TernaryBitPlane64x64 {
        let mut plane = TernaryBitPlane64x64::new();
        let hostile_lbl = NativeLabel::parse("reality.entity.hostile").ok();
        let hazard_lbl = NativeLabel::parse("reality.hazard.aoe").ok();
        let aff_lbl = NativeLabel::parse("reality.affordance.interactable").ok();

        for (idx, node) in self.entities.values().enumerate() {
            let gx = idx % GRID_SIDE;
            let gy = (idx / GRID_SIDE) % GRID_SIDE;
            let is_neg = node.keep_out
                || matches!(
                    node.epistemic_state,
                    NodeEpistemicState::NeedsRecheck { .. }
                )
                || (node.archetype_origin.is_some()
                    && (hostile_lbl.is_some_and(|l| node.components.contains(&l))
                        || hazard_lbl.is_some_and(|l| node.components.contains(&l))));
            let is_pos = !is_neg
                && node.archetype_origin.is_some()
                && aff_lbl.is_some_and(|l| node.components.contains(&l));
            if is_neg {
                plane.set(gx, gy, Trit::Neg);
            } else if is_pos {
                plane.set(gx, gy, Trit::Pos);
            }
        }
        plane
    }

    /// Seeds missing/unobserved ECS slots on spawned archetype roots from non-quarantined
    /// [`ExternalPriorStore`] entries while strictly enforcing `Live > ExternalPrior` non-clobber.
    pub fn apply_external_priors(&mut self, store: &ExternalPriorStore) -> usize {
        let mut seeded = 0usize;
        for prior in store.active_priors() {
            if prior.trust == TrustLevel::Quarantined {
                continue;
            }
            if let PriorKind::StaticFact {
                target_archetype,
                component,
                property_key,
                property_value,
            } = &prior.kind
            {
                let matching_ids: Vec<EntityId> = self
                    .entities
                    .values()
                    .filter(|node| {
                        if node.archetype_origin.as_deref() != Some(target_archetype.as_str()) {
                            return false;
                        }
                        // Target only the archetype root node, not its nested child sub-entities.
                        !node
                            .parent
                            .and_then(|pid| self.entities.get(&pid))
                            .is_some_and(|p| {
                                p.archetype_origin.as_deref() == Some(target_archetype.as_str())
                            })
                    })
                    .map(|n| n.id)
                    .collect();
                for id in matching_ids {
                    let Some(node) = self.entities.get_mut(&id) else {
                        continue;
                    };
                    // Strict Precedence Rule: never clobber an observed live sensor value.
                    let has_live = !matches!(node.epistemic_state, NodeEpistemicState::Unobserved);
                    if let Some(comp) = component {
                        if node.components.insert(*comp) {
                            seeded += 1;
                        }
                    }
                    if let (Some(k), Some(v)) = (property_key, property_value) {
                        if !has_live && !node.properties.contains_key(k) {
                            node.properties.insert(*k, v.clone());
                            seeded += 1;
                        }
                    }
                }
            }
        }
        seeded
    }
}

/// Typed `MasterRegistry` capability parsing a [`GameLexiconPack`] JSON document into [`ShadowWorldSummary`].
pub struct InspectLexiconPack;

impl Capability for InspectLexiconPack {
    const ID: &'static str = "core.lexicon.shadow-ecs";
    type Request<'a> = &'a str;
    type Response = Result<ShadowWorldSummary, String>;
}

/// Stateless [`CapabilityProvider`] implementation for [`InspectLexiconPack`].
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeLexiconInspector;

impl CapabilityProvider<InspectLexiconPack> for NativeLexiconInspector {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(&self, input: &str) -> Result<ShadowWorldSummary, String> {
        let pack = GameLexiconPack::from_json(input)?;
        let world = ShadowEcsWorld::from_pack(&pack)?;
        Ok(world.summary())
    }
}

/// Separator between a skeleton path and the label it carries in a soft-path tag name.
pub const SKELETON_TAG_SEP: char = '#';

/// Soft-path tag name for `label` on the node at `path`: `/ui/hud/health#obs.vital.health_ratio`.
/// Rungs name tags this way, so the same rung reads any pack that mounts that label there.
pub fn skeleton_tag_name(path: &str, label: &str) -> String {
    format!("{path}{SKELETON_TAG_SEP}{label}")
}

/// True for names made by [`skeleton_tag_name`] (a skeleton path, the separator, a label).
pub fn is_skeleton_tag_name(name: &str) -> bool {
    name.starts_with('/') && name.contains(SKELETON_TAG_SEP)
}

/// Appends the numeric tags one value gives under `base`: a bool is 1 or 0, an int or float
/// itself, a vector `.x/.y/.z`, a rectangle `.x/.y/.w/.h`. Non-empty text gives only
/// `.present` = 1, so a rung can ask whether a prompt is showing; the words stay readable on
/// the node itself. Bytes give none.
fn push_value_tags(base: &str, value: &LogicalValue, out: &mut Vec<(String, f64)>) {
    match value {
        LogicalValue::Bool(b) => out.push((base.to_string(), if *b { 1.0 } else { 0.0 })),
        LogicalValue::Int(i) => out.push((base.to_string(), *i as f64)),
        LogicalValue::Float(f) if f.is_finite() => out.push((base.to_string(), *f)),
        LogicalValue::Vec3([x, y, z]) => {
            for (axis, v) in [("x", x), ("y", y), ("z", z)] {
                if v.is_finite() {
                    out.push((format!("{base}.{axis}"), *v));
                }
            }
        }
        LogicalValue::Rect { x, y, w, h } => {
            for (part, v) in [("x", x), ("y", y), ("w", w), ("h", h)] {
                out.push((format!("{base}.{part}"), f64::from(*v)));
            }
        }
        LogicalValue::Text(s) if !s.is_empty() => out.push((format!("{base}.present"), 1.0)),
        _ => {}
    }
}

impl ShadowEcsWorld {
    /// Projects the world into soft-path tags for the ladder: every node's fresh Surface and
    /// Process reading (named by its mount's `obs_label` / `backend_label`) and every numeric
    /// property. A reading older than `max_age_ns` at `now_ns` is left out, so a source that
    /// stopped reporting reads as absent (fail closed) rather than as its last value.
    pub fn project_path_tags(&self, now_ns: u64, max_age_ns: u64) -> Vec<(String, f64)> {
        let mut out = Vec::new();
        let fresh = |ts: u64| now_ns.saturating_sub(ts) <= max_age_ns;
        // Collection instances live only as long as their last sync is fresh; each fresh mount
        // also gives `<parent>#<prefix>.count` so a rung can ask whether any instance exists.
        let mut stale_instances = BTreeSet::new();
        for m in &self.collection_mounts {
            match self.collection_live.get(&m.mount_id) {
                Some((ts, ids)) if fresh(*ts) => out.push((
                    skeleton_tag_name(
                        &m.parent_skeleton_path,
                        &format!("{}.count", m.instance_prefix),
                    ),
                    ids.len() as f64,
                )),
                Some((_, ids)) => stale_instances.extend(ids.iter().copied()),
                None => {}
            }
        }
        for node in self.entities.values() {
            if stale_instances.contains(&node.id) {
                continue;
            }
            if let Some(r) = node
                .surface_reading
                .as_ref()
                .filter(|r| fresh(r.timestamp_ns))
            {
                let label = node
                    .surface_mount
                    .as_ref()
                    .and_then(|m| m.obs_label)
                    .map_or(r.source_key.as_str(), |l| l.as_str());
                push_value_tags(&skeleton_tag_name(&node.path, label), &r.value, &mut out);
            }
            if let Some(r) = node
                .process_reading
                .as_ref()
                .filter(|r| fresh(r.timestamp_ns))
            {
                let label = node
                    .process_mounts
                    .iter()
                    .find(|m| {
                        m.observation_key == r.source_key
                            || m.mount_id == r.source_key.as_str()
                            || m.backend_label.as_str() == r.source_key.as_str()
                    })
                    .map_or(r.source_key.as_str(), |m| m.backend_label.as_str());
                push_value_tags(&skeleton_tag_name(&node.path, label), &r.value, &mut out);
            }
            for (label, value) in &node.properties {
                push_value_tags(
                    &skeleton_tag_name(&node.path, label.as_str()),
                    value,
                    &mut out,
                );
            }
        }
        out
    }
}

impl ShadowEcsWorld {
    /// Replaces the live instances of every collection mount reading `collection_key` with one
    /// node per record (`<parent>/<prefix>-<n>`), storing each mapped field under its
    /// `backend.*` label. Previous instances are removed first, so a creature that left the
    /// list leaves the world. Returns the number of instances per mount. Fails on a backwards
    /// timestamp, an unmounted key, or more records than a collection may decode.
    pub fn sync_collection_instances(
        &mut self,
        collection_key: &str,
        records: &[BTreeMap<String, LogicalValue>],
        timestamp_ns: u64,
    ) -> Result<usize, String> {
        let mounts: Vec<CollectionMountSpec> = self
            .collection_mounts
            .iter()
            .filter(|m| m.collection_key.as_str() == collection_key)
            .cloned()
            .collect();
        if mounts.is_empty() {
            return Err(format!("no collection_mount reads '{collection_key}'"));
        }
        if records.len() > crate::memory_plane::MAX_COLLECTION_RECORDS {
            return Err(format!(
                "{} records exceed {}",
                records.len(),
                crate::memory_plane::MAX_COLLECTION_RECORDS
            ));
        }
        for m in &mounts {
            if let Some((prev, _)) = self.collection_live.get(&m.mount_id) {
                if timestamp_ns < *prev {
                    return Err(format!(
                        "backward collection timestamp on '{}': {timestamp_ns} < {prev}",
                        m.mount_id
                    ));
                }
            }
            if let Some((_, old)) = self.collection_live.remove(&m.mount_id) {
                for id in old {
                    self.remove_leaf(id);
                }
            }
            let mut ids = Vec::with_capacity(records.len());
            for (i, rec) in records.iter().enumerate() {
                let path = format!("{}/{}-{i}", m.parent_skeleton_path, m.instance_prefix);
                let id = self.ensure_node(&path, &[], None)?;
                let node = self
                    .entities
                    .get_mut(&id)
                    .ok_or_else(|| "missing collection instance node".to_string())?;
                for (field, label) in &m.field_labels {
                    if let Some(v) = rec.get(field) {
                        v.validate()?;
                        node.properties.insert(*label, v.clone());
                    }
                }
                ids.push(id);
            }
            self.collection_live
                .insert(m.mount_id.clone(), (timestamp_ns, ids));
        }
        Ok(records.len())
    }

    /// Removes a childless node from the tree and its parent's child list.
    fn remove_leaf(&mut self, id: EntityId) {
        if let Some(node) = self.entities.remove(&id) {
            self.path_index.remove(&node.path);
            if let Some(parent) = node.parent.and_then(|p| self.entities.get_mut(&p)) {
                parent.children.retain(|c| *c != id);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn sample_w101_pack_json() -> &'static str {
        r#"{
          "schema_version": 1,
          "workspace_id": "w101",
          "pack_revision": "w101-v1.0.0",
          "game_build_fingerprint": "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960",
          "presets": ["vital_hud", "spatial_3d_zone", "modal_slot_inventory", "turn_tactical_arena"],
          "maelstrom_surface": {
            "ui_mounts": [
              {
                "mount_id": "w101.hud.health",
                "skeleton_path": "/ui/hud/health",
                "widget_kind": "bar",
                "roi_ref": "hud.health",
                "sensor_ref": "vital.health_ratio",
                "obs_label": "obs.vital.health_ratio"
              },
              {
                "mount_id": "w101.hud.interact",
                "skeleton_path": "/ui/prompts/interact",
                "widget_kind": "prompt",
                "roi_ref": "hud.interactionPrompt",
                "sensor_ref": "hud.prompt_text",
                "obs_label": "obs.ui.prompt_text"
              }
            ],
            "action_mounts": [
              {
                "binding_ref": "MoveForward",
                "verb": "Navigate",
                "act_label": "act.navigate.forward",
                "target_skeleton_path": "/world/active_zone/player",
                "status": "Verified",
                "provenance": "ManualSeed"
              },
              {
                "binding_ref": "Interact",
                "verb": "Manipulate",
                "act_label": "act.manipulate.interact",
                "target_skeleton_path": "/ui/prompts/interact",
                "status": "Verified",
                "provenance": "ManualSeed"
              }
            ]
          },
          "marionette_process": {
            "mode": "memory_and_ui_tree",
            "backend_mounts": [
              {
                "mount_id": "w101.ui_tree.health_globe",
                "skeleton_path": "/ui/hud/health",
                "channel": { "kind": "engine_ui_tree", "window_path": "RootWindow/HUD/HealthGlobe" },
                "observation_key": "backend.vital.health_ratio",
                "backend_label": "backend.vital.health_ratio",
                "agreement_tolerance": 0.05,
                "status": "Candidate",
                "provenance": "StaticWadExtract"
              },
              {
                "mount_id": "w101.mem.pose",
                "skeleton_path": "/world/active_zone/player",
                "channel": { "kind": "memory_binding", "binding_key": "world.player.pose_xyz" },
                "observation_key": "world.player.pose_xyz",
                "backend_label": "backend.spatial.pose3d",
                "status": "Candidate",
                "provenance": "EmpiricalLiveObservation"
              }
            ]
          },
          "archetypes": {
            "w101:enemy-variant-924": {
              "parent_skeleton_path": "/world/active_zone/occupants",
              "components": ["reality.entity.hostile", "reality.tier.mob", "reality.affordance.interactable"],
              "properties": {
                "knowledge.prop.variant_code": { "kind": "int", "data": 924 },
                "knowledge.prop.element_or_school": { "kind": "text", "data": "Death" }
              },
              "status": "Candidate",
              "provenance": "StaticWadExtract",
              "children": [
                {
                  "segment": "aggro_ring",
                  "components": ["reality.hazard.aoe"]
                }
              ]
            },
            "w101:ui_spellbook_window": {
              "parent_skeleton_path": "/ui/modals/primary_window",
              "components": ["ui.layer.modals", "ui.state.visible"],
              "widget_kind": "list",
              "status": "Verified",
              "provenance": "ManualSeed",
              "children": [
                {
                  "segment": "deck_tab",
                  "components": ["ui.widget.slot", "ui.state.interactive"],
                  "widget_kind": "slot"
                },
                {
                  "segment": "crown_shop_upsell",
                  "components": ["ui.widget.button"],
                  "widget_kind": "button",
                  "keep_out": true
                }
              ]
            }
          },
          "verb_bindings": {
            "Navigate": ["MoveForward"],
            "Manipulate": ["Interact"],
            "Observe": ["vital.health_ratio"]
          }
        }"#
    }

    fn sample_mc_pack_json() -> &'static str {
        r#"{
          "schema_version": 1,
          "workspace_id": "minecraft",
          "pack_revision": "mc-starter-v0.2.0",
          "game_build_fingerprint": "auto",
          "presets": ["vital_hud", "spatial_3d_zone", "modal_slot_inventory", "continuous_survival_hotbar"],
          "maelstrom_surface": {
            "ui_mounts": [
              {
                "mount_id": "mc.hud.hearts",
                "skeleton_path": "/ui/hud/health",
                "widget_kind": "bar",
                "roi_ref": "hud.hearts",
                "sensor_ref": "vital.health_ratio",
                "obs_label": "obs.vital.health_ratio"
              },
              {
                "mount_id": "mc.hud.actionbar",
                "skeleton_path": "/ui/prompts/interact",
                "widget_kind": "prompt",
                "roi_ref": "hud.actionbar",
                "sensor_ref": "hud.prompt_text",
                "obs_label": "obs.ui.prompt_text"
              }
            ],
            "action_mounts": [
              {
                "binding_ref": "MoveForward",
                "verb": "Navigate",
                "act_label": "act.navigate.forward",
                "target_skeleton_path": "/world/active_zone/player",
                "status": "Verified",
                "provenance": "ManualSeed"
              },
              {
                "binding_ref": "Interact",
                "verb": "Manipulate",
                "act_label": "act.manipulate.interact",
                "target_skeleton_path": "/ui/prompts/interact",
                "status": "Verified",
                "provenance": "ManualSeed"
              }
            ]
          },
          "marionette_process": {
            "mode": "save_and_package_only",
            "backend_mounts": [
              {
                "mount_id": "mc.save.health",
                "skeleton_path": "/ui/hud/health",
                "channel": { "kind": "save_artifact", "field_path": "player.health_ratio" },
                "observation_key": "backend.vital.health_ratio",
                "backend_label": "backend.vital.health_ratio",
                "agreement_tolerance": 0.05,
                "status": "Verified",
                "provenance": "ManualSeed"
              }
            ]
          },
          "archetypes": {
            "minecraft:creeper": {
              "parent_skeleton_path": "/world/active_zone/occupants",
              "components": ["reality.entity.hostile", "reality.tier.mob"],
              "status": "Candidate",
              "provenance": "ManualSeed",
              "children": [
                {
                  "segment": "blast_radius",
                  "components": ["reality.hazard.aoe"]
                }
              ]
            }
          },
          "verb_bindings": {
            "Navigate": ["MoveForward"],
            "Manipulate": ["Interact"],
            "Observe": ["vital.health_ratio"]
          }
        }"#
    }

    #[test]
    fn test_frozen_lexicon_keys_are_valid_logical_keys_and_disjoint() {
        let mut seen = BTreeSet::new();
        for &(raw, ns) in FROZEN_NATIVE_LEXICON {
            assert!(seen.insert(raw), "duplicate frozen lexicon key: {raw}");
            let lk = LogicalKey::new(raw).expect("valid LogicalKey");
            assert_eq!(lk.as_str(), raw);
            let parsed = NativeLabel::parse(raw).expect("parses");
            assert_eq!(parsed.namespace(), ns);
            let expected_prefix = match ns {
                NativeNamespace::Reality => "reality.",
                NativeNamespace::Ui => "ui.",
                NativeNamespace::Obs => "obs.",
                NativeNamespace::Backend => "backend.",
                NativeNamespace::Act => "act.",
                NativeNamespace::Knowledge => "knowledge.",
            };
            assert!(
                raw.starts_with(expected_prefix),
                "key '{raw}' does not match namespace prefix '{expected_prefix}'"
            );
        }
    }

    #[test]
    fn test_unknown_or_cross_namespace_labels_fail_closed() {
        assert!(NativeLabel::parse("enemy-variant-924").is_err());
        assert!(NativeLabel::parse("obs.invented.key").is_err());

        // Mapping a Surface UI obs_label to an `act.*` key must fail closed.
        let bad_ns = sample_w101_pack_json()
            .replace("\"obs.vital.health_ratio\"", "\"act.navigate.forward\"");
        let err = GameLexiconPack::from_json(&bad_ns).unwrap_err();
        assert!(err.contains("obs.* namespace"), "got: {err}");

        // Memory-write verb in Marionette process channel must fail closed.
        let bad_write =
            sample_w101_pack_json().replace("world.player.pose_xyz", "world.write_player_pose");
        let err = GameLexiconPack::from_json(&bad_write).unwrap_err();
        assert!(err.contains("read-only Marionette boundary"), "got: {err}");
    }

    #[test]
    fn test_branching_ui_tree_and_enemy_variant_924_archetype_spawn() {
        let pack = GameLexiconPack::from_json(sample_w101_pack_json()).expect("valid w101 pack");
        let mut world = ShadowEcsWorld::from_pack(&pack).expect("world");

        world
            .spawn_archetype("w101:enemy-variant-924", "inst1")
            .expect("spawn enemy-variant-924");
        world
            .spawn_archetype("w101:ui_spellbook_window", "open1")
            .expect("spawn spellbook subtree");

        let hostile = NativeLabel::parse("reality.entity.hostile").expect("label");
        let mob_hits = world.query(&EcsQuery::new().with(hostile).under("/world/active_zone"));
        // Includes `/world/active_zone/duel_arena/hostiles` container + spawned `enemy-variant-924#inst1`
        assert!(mob_hits
            .iter()
            .any(|n| n.archetype_origin.as_deref() == Some("w101:enemy-variant-924")));

        // Nested child `aggro_ring` is spawned under the enemy instance.
        let aoe = NativeLabel::parse("reality.hazard.aoe").expect("aoe");
        let hazard_hits = world.query(
            &EcsQuery::new()
                .with(aoe)
                .under("/world/active_zone/occupants"),
        );
        assert_eq!(hazard_hits.len(), 1);
        assert!(hazard_hits[0].path.ends_with("/aggro_ring"));

        // Keep-out child (`crown_shop_upsell`) blocks mutation while sibling `deck_tab` is admissible.
        let deck_tab = "/ui/modals/primary_window/w101:ui_spellbook_window#open1/deck_tab";
        let keep_out_btn =
            "/ui/modals/primary_window/w101:ui_spellbook_window#open1/crown_shop_upsell";
        world
            .check_mutation_admissible(deck_tab)
            .expect("deck_tab ok");
        let veto = world.check_mutation_admissible(keep_out_btn).unwrap_err();
        assert!(veto.contains("keep_out"), "got: {veto}");
    }

    #[test]
    fn test_cross_game_w101_and_minecraft_ecs_parity() {
        let w101_pack = GameLexiconPack::from_json(sample_w101_pack_json()).expect("w101");
        let mc_pack = GameLexiconPack::from_json(sample_mc_pack_json()).expect("mc");

        let mut w101_world = ShadowEcsWorld::from_pack(&w101_pack).expect("w101 world");
        let mut mc_world = ShadowEcsWorld::from_pack(&mc_pack).expect("mc world");

        w101_world
            .spawn_archetype("w101:enemy-variant-924", "1")
            .expect("spawn w101 hostile");
        mc_world
            .spawn_archetype("minecraft:creeper", "1")
            .expect("spawn mc hostile");

        // Feed both Surface + Process health + Surface interact prompt into both worlds!
        for world in [&mut w101_world, &mut mc_world] {
            world
                .ingest_observation(&Observation {
                    key: LogicalKey::new("vital.health_ratio").expect("k"),
                    value: LogicalValue::Float(0.80),
                    plane: AttachmentPlane::Surface,
                    epoch_generation: 1,
                    timestamp_ns: 1_000_000,
                    source: "surface.gauge".into(),
                })
                .expect("ingest surface hp");
            world
                .ingest_observation(&Observation {
                    key: LogicalKey::new("backend.vital.health_ratio").expect("k"),
                    value: LogicalValue::Float(0.82),
                    plane: AttachmentPlane::Process,
                    epoch_generation: 1,
                    timestamp_ns: 1_010_000,
                    source: "marionette.read".into(),
                })
                .expect("ingest backend hp");
            world
                .ingest_observation(&Observation {
                    key: LogicalKey::new("hud.prompt_text").expect("k"),
                    value: LogicalValue::Text("Interact".into()),
                    plane: AttachmentPlane::Surface,
                    epoch_generation: 1,
                    timestamp_ns: 1_015_000,
                    source: "surface.ocr".into(),
                })
                .expect("ingest prompt");
            world.reconcile_planes(1_020_000, 500_000);
        }

        // Identical native telemetry projection, screen-state shape, hostile ECS query, and verb resolution!
        let w101_tel = w101_world.project_telemetry(true);
        let mc_tel = mc_world.project_telemetry(true);
        assert_eq!(w101_tel.health_ratio, Some(0.82));
        assert_eq!(mc_tel.health_ratio, Some(0.82));
        assert!(w101_tel.interact_prompt && mc_tel.interact_prompt);
        assert_eq!(w101_tel.hazard_count, mc_tel.hazard_count);

        assert_eq!(
            w101_world.resolve_verb_bindings(CapabilityVerb::Navigate),
            mc_world.resolve_verb_bindings(CapabilityVerb::Navigate)
        );
        let screen_w101 = w101_world.project_screen_state("hud");
        let screen_mc = mc_world.project_screen_state("hud");
        assert_eq!(screen_w101.widgets.len(), screen_mc.widgets.len());
    }

    #[test]
    fn test_dual_plane_disagreement_and_keep_out_fail_closed() {
        let pack = GameLexiconPack::from_json(sample_w101_pack_json()).expect("w101");
        let mut world = ShadowEcsWorld::from_pack(&pack).expect("world");

        // Surface says 0.90 HP while Marionette says 0.20 HP (exceeds 0.05 tolerance).
        world
            .ingest_observation(&Observation {
                key: LogicalKey::new("vital.health_ratio").expect("k"),
                value: LogicalValue::Float(0.90),
                plane: AttachmentPlane::Surface,
                epoch_generation: 1,
                timestamp_ns: 2_000_000,
                source: "surface.gauge".into(),
            })
            .expect("surface");
        world
            .ingest_observation(&Observation {
                key: LogicalKey::new("backend.vital.health_ratio").expect("k"),
                value: LogicalValue::Float(0.20),
                plane: AttachmentPlane::Process,
                epoch_generation: 1,
                timestamp_ns: 2_005_000,
                source: "marionette.read".into(),
            })
            .expect("process");
        world.reconcile_planes(2_010_000, 500_000);

        let health_node = world.entity_by_path("/ui/hud/health").expect("node");
        assert!(matches!(
            health_node.epistemic_state,
            NodeEpistemicState::NeedsRecheck { .. }
        ));
        assert!(world.check_mutation_admissible("/ui/hud/health").is_err());
        // Disagreement withholds health_ratio (`None`) instead of guessing!
        assert_eq!(world.project_telemetry(true).health_ratio, None);
    }

    #[test]
    fn test_five_domain_brain_and_lowering_cross_game_parity() {
        let w101_pack = GameLexiconPack::from_json(sample_w101_pack_json()).expect("w101");
        let mc_pack = GameLexiconPack::from_json(sample_mc_pack_json()).expect("mc");

        let mut w101_world = ShadowEcsWorld::from_pack(&w101_pack).expect("w101 world");
        let mut mc_world = ShadowEcsWorld::from_pack(&mc_pack).expect("mc world");

        // 1. Both start Unknown -> collapse strictly to [HoldSafe] -> CommandAction::InspectOnly.
        for world in [&w101_world, &mc_world] {
            let aff = world.synthesize_affordances();
            assert_eq!(aff.len(), 1);
            assert!(matches!(aff[0].action, AffordanceAction::HoldSafe));
            let intent = EmulatorBrain::select_intent(world, &aff);
            let cmd = world.lower_intent_to_command(&intent, &aff).expect("lower");
            assert_eq!(cmd.action, CommandAction::InspectOnly);
            assert!(!cmd.requires_input_lease());
        }

        // 2. Both enter ActiveExploration + FreeRoam3D/RealTime with an active interact prompt.
        for world in [&mut w101_world, &mut mc_world] {
            world.macro_phase = MacroPhase::ActiveExploration;
            world.topology = SpaceTimeTopology {
                space: SpaceModel::FreeRoam3D,
                time: TimeModel::RealTime,
            };
            world
                .ingest_observation(&Observation {
                    key: LogicalKey::new("hud.prompt_text").expect("k"),
                    value: LogicalValue::Text("Press X / Right Click".into()),
                    plane: AttachmentPlane::Surface,
                    epoch_generation: 1,
                    timestamp_ns: 10_000,
                    source: "surface.ocr".into(),
                })
                .expect("ingest prompt");
            world.reconcile_planes(10_500, 500_000);

            let aff = world.synthesize_affordances();
            let intent = EmulatorBrain::select_intent(world, &aff);
            assert!(matches!(intent.action, AffordanceAction::InteractTarget));
            let cmd = world.lower_intent_to_command(&intent, &aff).expect("lower");
            assert!(matches!(cmd.action, CommandAction::TapKey { .. }));
            assert!(cmd.requires_input_lease());
        }

        // 3. Intra-game regime shift in W101: FreeRoam3D -> ActiveCombatTurnBased (TacticalRing).
        w101_world.macro_phase = MacroPhase::ActiveCombatTurnBased;
        w101_world.topology = SpaceTimeTopology {
            space: SpaceModel::TacticalRing,
            time: TimeModel::TurnBasedPlayerWindow,
        };
        w101_world.economy.pools.insert(
            PoolKind::Secondary,
            ResourcePool {
                kind: PoolKind::Secondary,
                current: 6.0,
                max: 14.0,
                ratio: 6.0 / 14.0,
                reserved_floor: 0.0,
            },
        );
        // Spawn a hostile inside duel_arena/hostiles by spawning enemy-variant-924 or adding node.
        w101_world
            .ensure_node(
                "/world/active_zone/duel_arena/hostiles/w101:boss#1",
                &["reality.entity.hostile", "reality.tier.boss"],
                None,
            )
            .expect("spawn duel boss");
        if let Some(boss_id) = w101_world
            .path_index
            .get("/world/active_zone/duel_arena/hostiles/w101:boss#1")
            .copied()
        {
            if let Some(node) = w101_world.entities.get_mut(&boss_id) {
                node.archetype_origin = Some("w101:boss".into());
                node.overlay_anchor = OverlayAnchor::ScreenRect {
                    x: 420,
                    y: 120,
                    w: 140,
                    h: 180,
                };
            }
        }
        let combat_aff = w101_world.synthesize_affordances();
        let combat_intent = EmulatorBrain::select_intent(&w101_world, &combat_aff);
        assert!(matches!(
            combat_intent.action,
            AffordanceAction::ExecuteAbility { .. }
        ));
        let combat_cmd = w101_world
            .lower_intent_to_command(&combat_intent, &combat_aff)
            .expect("lower click");
        assert_eq!(combat_cmd.action, CommandAction::Click);

        // TurnBasedWaiting collapses back to HoldSafe immediately.
        w101_world.topology.time = TimeModel::TurnBasedWaiting;
        assert_eq!(w101_world.synthesize_affordances().len(), 1);
    }

    #[test]
    fn test_multiradix_zero_pixel_projection_and_ternary_occupancy() {
        let pack = GameLexiconPack::from_json(sample_w101_pack_json()).expect("w101");
        let mut world = ShadowEcsWorld::from_pack(&pack).expect("world");
        world.macro_phase = MacroPhase::ActiveExploration;
        world.topology = SpaceTimeTopology {
            space: SpaceModel::FreeRoam3D,
            time: TimeModel::RealTime,
        };
        world
            .ingest_observation(&Observation {
                key: LogicalKey::new("vital.health_ratio").expect("k"),
                value: LogicalValue::Float(0.75),
                plane: AttachmentPlane::Surface,
                epoch_generation: 1,
                timestamp_ns: 1_000,
                source: "surface.gauge".into(),
            })
            .expect("hp");
        world.reconcile_planes(1_100, 500_000);
        world.sync_economy_from_hud();
        world
            .spawn_archetype("w101:enemy-variant-924", "1")
            .expect("spawn hostile");

        let aff = world.synthesize_affordances();
        let mut frame = MultiRadixStateFrame::new();
        world.project_to_multiradix(42, &aff, &mut frame);

        assert_eq!(frame.tick_seq(), 42);
        assert_eq!(frame.ro_cells()[0], MacroPhase::ActiveExploration.to_code());
        assert_eq!(frame.ro_cells()[3], 750); // 0.75 -> 750 permille
        assert_eq!(frame.ro_cells()[48 * GRID_SIDE], aff.len() as u16);

        let plane = world.build_ternary_occupancy_plane();
        let neg_count: u32 = plane.neg_words.iter().map(|w| w.count_ones()).sum();
        assert!(neg_count >= 1, "expected hostile/hazard negative trit");
    }

    #[test]
    fn test_external_prior_seeding_respects_live_precedence() {
        use crate::external_prior::{ExternalPrior, PriorProvenance, PriorSourceKind};

        let pack = GameLexiconPack::from_json(sample_w101_pack_json()).expect("w101");
        let mut world = ShadowEcsWorld::from_pack(&pack).expect("world");
        world
            .spawn_archetype("w101:enemy-variant-924", "1")
            .expect("spawn");

        let mut store = ExternalPriorStore::new();
        store
            .insert(ExternalPrior {
                id: 1,
                trust: TrustLevel::ExternalPrior,
                provenance: PriorProvenance {
                    source_id: 7,
                    source_uri: "https://wiki.example/enemy924".into(),
                    source_kind: PriorSourceKind::WikiCatalog,
                    app_version_sha256:
                        "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960".into(),
                    confirmations: 0,
                    contradictions: 0,
                    ingested_at_ms: 100,
                },
                kind: PriorKind::StaticFact {
                    target_archetype: "w101:enemy-variant-924".into(),
                    component: Some(NativeLabel::parse("reality.role.quest_giver").unwrap()),
                    property_key: Some(
                        NativeLabel::parse("knowledge.prop.element_or_school").unwrap(),
                    ),
                    // Already populated as "Death" on the archetype — must NOT overwrite existing value!
                    property_value: Some(LogicalValue::Text("Storm".into())),
                },
            })
            .unwrap();

        let seeded = world.apply_external_priors(&store);
        assert_eq!(seeded, 1); // Only the missing marker component was seeded.
        let path = "/world/active_zone/occupants/w101:enemy-variant-924#1";
        let node = world.entity_by_path(path).expect("node");
        assert_eq!(
            node.properties
                .get(&NativeLabel::parse("knowledge.prop.element_or_school").unwrap()),
            Some(&LogicalValue::Text("Death".into()))
        );
        assert!(node
            .components
            .contains(&NativeLabel::parse("reality.role.quest_giver").unwrap()));
    }
}
