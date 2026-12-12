//! `data_service`: Typed 6-domain categorized data store and topic-filtered pub/sub contracts.
//!
//! Organizes Maelstrom's runtime truth into six explicit domains:
//! 1. `Context`: Ephemeral spatial/scene observations (zone, pose, combat/dialogue/UI prompts).
//! 2. `Knowledge`: Static & distilled game packs (`WorldTopologyPack`, `CombatKnowledgePack`, cards).
//! 3. `Intent`: Active quest objective, progression stage, maintenance detours, dungeon floor state.
//! 4. `Resources`: Wizard vitals, energy, gold, backpack, stats, milestones, teleport/sigil timers.
//! 5. `Actions`: Registered capabilities, active operation/input lease, latches, and last receipt.
//! 6. `Governance`: Operating mode, dispatch gate state, recovery phase, and backend safety policy.

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.data.categorized-store",
        inputs: &["domain-publications"],
        outputs: &["topic-snapshots"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Deserializer, Serialize};

pub mod registry;
pub use registry::{
    CallError, CallSpec, Capability, CapabilityProvider, CapabilityProviderMut, MasterRegistry,
    ModuleRegistry, RegistryError, Resolution,
};

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Bitmask topics corresponding to the 6 categorized data domains.
#[repr(u32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DataTopic {
    Context = 1 << 0,
    Knowledge = 1 << 1,
    Intent = 1 << 2,
    Resources = 1 << 3,
    Actions = 1 << 4,
    Governance = 1 << 5,
}

/// Bitmask filter over `DataTopic` domains for topic-scoped subscriptions and snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DataTopicMask(pub u32);

impl DataTopicMask {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(0x3F);

    pub const fn from_topic(t: DataTopic) -> Self {
        Self(t as u32)
    }

    pub const fn contains(self, t: DataTopic) -> bool {
        (self.0 & (t as u32)) != 0
    }

    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn from_u32(bits: u32) -> Self {
        Self(bits & Self::ALL.0)
    }
}

/// Stable identity linking an adapter's internal snapshot, the Rust ingestion receipt,
/// and downstream subscriber readbacks so live qualification can verify end-to-end data flow.
///
/// Fails closed via [`ObservationIdentity::validate`] if any required identity string is blank
/// or `captured_ms == 0` (un-timestamped snapshots are rejected).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservationIdentity {
    pub observation_id: String,
    pub game_id: String,
    pub provider_id: String,
    pub provider_present: bool,
    pub target_pid: Option<u32>,
    pub target_hwnd: Option<u64>,
    pub captured_ms: u64,
}

impl ObservationIdentity {
    /// Validates that required identity fields are populated and the observation is timestamped.
    pub fn validate(&self) -> Result<(), String> {
        if self.observation_id.trim().is_empty() {
            return Err("observation_identity.observation_id must not be empty".to_string());
        }
        if self.game_id.trim().is_empty() {
            return Err("observation_identity.game_id must not be empty".to_string());
        }
        if self.provider_id.trim().is_empty() {
            return Err("observation_identity.provider_id must not be empty".to_string());
        }
        if self.captured_ms == 0 {
            return Err("observation_identity.captured_ms must be > 0".to_string());
        }
        Ok(())
    }
}

/// Tri-state (`Option<bool>`) representation of context flags so an absent or partial provider
/// preserves `None` (unknown) rather than fabricating `false` for unobserved booleans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservedContextBooleans {
    pub loading: Option<bool>,
    pub grounded: Option<bool>,
    pub in_combat: Option<bool>,
    pub in_dungeon_instance: Option<bool>,
    pub dialogue_open: Option<bool>,
    pub tutorial_active: Option<bool>,
    pub silver_chest_open: Option<bool>,
    pub fishing_pond_active: Option<bool>,
}

impl ObservedContextBooleans {
    /// Returns `true` when every context boolean is unobserved (`None`).
    pub const fn all_unknown(&self) -> bool {
        self.loading.is_none()
            && self.grounded.is_none()
            && self.in_combat.is_none()
            && self.in_dungeon_instance.is_none()
            && self.dialogue_open.is_none()
            && self.tutorial_active.is_none()
            && self.silver_chest_open.is_none()
            && self.fishing_pond_active.is_none()
    }

    /// Returns how many of the 8 context booleans have an observed value (`Some(_)`).
    pub const fn observed_count(&self) -> usize {
        self.loading.is_some() as usize
            + self.grounded.is_some() as usize
            + self.in_combat.is_some() as usize
            + self.in_dungeon_instance.is_some() as usize
            + self.dialogue_open.is_some() as usize
            + self.tutorial_active.is_some() as usize
            + self.silver_chest_open.is_some() as usize
            + self.fishing_pond_active.is_some() as usize
    }
}

/// Neutral UI-tree node exported inside an [`AdapterInternalSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AdapterUiTreeNode {
    pub node_id: String,
    pub class_name: Option<String>,
    pub label: Option<String>,
    pub visible: Option<bool>,
}

/// Timestamped internal observation snapshot emitted by a game adapter for ingestion into
/// Rust's `DataTopic::Context` domain.
///
/// Read-only tracked quest/journal facts observed by a sensor or adapter provider.
///
/// Every identity and text field is optional (`None` = unobserved, never fabricated);
/// `observed_ms` records the exact capture timestamp of this journal snapshot (`0` = unknown).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedQuestJournal {
    /// Stable quest identifier when supplied by a memory/UI-tree/recorded producer
    /// (`None` for OCR-only producers that cannot observe a stable ID).
    #[serde(default)]
    pub quest_id: Option<String>,
    /// Stable quest stage/step identifier when supplied by a producer (`None` if unobserved).
    #[serde(default)]
    pub stage_id: Option<String>,
    /// Visible tracked quest title (`None` if unobserved).
    #[serde(default)]
    pub quest_title: Option<String>,
    /// Visible tracked objective text (`None` if unobserved).
    #[serde(default)]
    pub objective_text: Option<String>,
    /// Capture timestamp (`ms`) when this journal snapshot was observed (`0` = unknown).
    #[serde(default)]
    pub observed_ms: u64,
    /// Independent completion flag (`Some(true)` only when explicitly observed).
    #[serde(default)]
    pub quest_completed: Option<bool>,
    /// Provenance tag identifying the producer (e.g. `"sensor:cached-frame"`, `"recorded-journal"`).
    #[serde(default)]
    pub source: Option<String>,
}

/// One observed container. Omitted slots are unknown; an included slot without an item is empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryObservation {
    pub container_id: String,
    pub capacity: u16,
    pub selected_slot: Option<u16>,
    pub slots: Vec<InventorySlotObservation>,
}

/// One slot the provider actually observed; `item: None` means observed empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventorySlotObservation {
    pub index: u16,
    pub item: Option<ObservedInventoryItem>,
}

/// The item recognized in an occupied slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedInventoryItem {
    pub item_id: String,
    /// None when the identity was recognized but the stack count was unreadable.
    pub count: Option<u32>,
}

impl InventoryObservation {
    fn validate(&self) -> Result<(), String> {
        if self.container_id.trim().is_empty()
            || self.capacity == 0
            || self
                .selected_slot
                .is_some_and(|index| index >= self.capacity)
            || self.slots.len() > self.capacity as usize
        {
            return Err("invalid inventory container bounds".into());
        }
        let mut seen = alloc::collections::BTreeSet::new();
        for slot in &self.slots {
            if slot.index >= self.capacity
                || !seen.insert(slot.index)
                || slot
                    .item
                    .as_ref()
                    .is_some_and(|item| item.item_id.trim().is_empty() || item.count == Some(0))
            {
                return Err("invalid inventory slot or stack".into());
            }
        }
        Ok(())
    }
}
/// Fail-closed invariants enforced by [`AdapterInternalSnapshot::validate`]:
/// - `identity` must pass [`ObservationIdentity::validate`] (non-blank IDs and `captured_ms > 0`).
/// - When `identity.provider_present == false`, all `booleans` MUST remain `None` (unknown),
///   `ui_node_count` MUST be `0`, `ui_tree_nodes` MUST be empty, and `zone`, `position`,
///   `yaw_rad`, and `active_ui_prompt` MUST be `None` so an absent provider never fabricates state.
/// - When `ui_tree_nodes` is non-empty, `ui_node_count` must match `ui_tree_nodes.len()`.
/// - Any supplied `position` or `yaw_rad` values must be finite.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AdapterInternalSnapshot {
    pub identity: ObservationIdentity,
    pub zone: Option<String>,
    pub position: Option<[f64; 3]>,
    pub yaw_rad: Option<f64>,
    pub booleans: ObservedContextBooleans,
    pub active_ui_prompt: Option<String>,
    pub ui_node_count: usize,
    #[serde(default, deserialize_with = "null_as_default")]
    pub ui_tree_nodes: Vec<AdapterUiTreeNode>,
    /// Optional provenance-tagged tracked quest/journal observation (`None` when unobserved).
    #[serde(default)]
    pub tracked_quest: Option<ObservedQuestJournal>,
    #[serde(default)]
    pub inventory: Option<InventoryObservation>,
    /// Optional tri-state observed HUD vitals bound to `self.identity` (`None` when this
    /// provider does not observe vitals).
    #[serde(default)]
    pub observed_vitals: Option<ObservedResourceVitals>,
}

impl AdapterInternalSnapshot {
    /// Constructs a canonical absent-provider snapshot where `provider_present == false`
    /// and every unobserved context boolean is preserved as `None` (unknown).
    pub fn absent_provider(
        observation_id: impl Into<String>,
        game_id: impl Into<String>,
        provider_id: impl Into<String>,
        target_pid: Option<u32>,
        target_hwnd: Option<u64>,
        captured_ms: u64,
    ) -> Self {
        Self {
            identity: ObservationIdentity {
                observation_id: observation_id.into(),
                game_id: game_id.into(),
                provider_id: provider_id.into(),
                provider_present: false,
                target_pid,
                target_hwnd,
                captured_ms,
            },
            zone: None,
            position: None,
            yaw_rad: None,
            booleans: ObservedContextBooleans::default(),
            active_ui_prompt: None,
            ui_node_count: 0,
            ui_tree_nodes: Vec::new(),
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        }
    }

    /// Validates snapshot identity, numeric finiteness, UI-tree count consistency, and
    /// absent-provider unknown-state invariants.
    pub fn validate(&self) -> Result<(), String> {
        self.identity.validate()?;
        if let Some(pos) = self.position {
            if !pos.iter().all(|v| v.is_finite()) {
                return Err("adapter_snapshot.position must contain finite values".to_string());
            }
        }
        if let Some(yaw) = self.yaw_rad {
            if !yaw.is_finite() {
                return Err("adapter_snapshot.yaw_rad must be finite".to_string());
            }
        }
        if !self.ui_tree_nodes.is_empty() && self.ui_node_count != self.ui_tree_nodes.len() {
            return Err(alloc::format!(
                "adapter_snapshot.ui_node_count ({}) does not match ui_tree_nodes.len() ({})",
                self.ui_node_count,
                self.ui_tree_nodes.len()
            ));
        }
        if let Some(inv) = &self.inventory {
            inv.validate()?;
        }
        if let Some(quest) = &self.tracked_quest {
            if quest.observed_ms > self.identity.captured_ms {
                return Err(alloc::format!(
                    "adapter_snapshot.tracked_quest.observed_ms ({}) exceeds identity.captured_ms ({})",
                    quest.observed_ms,
                    self.identity.captured_ms
                ));
            }
        }
        if let Some(vitals) = self.observed_vitals {
            for ratio in [vitals.health_ratio, vitals.mana_ratio, vitals.energy_ratio]
                .into_iter()
                .flatten()
            {
                if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
                    return Err(
                        "adapter_snapshot.observed_vitals ratios must be finite within 0.0..=1.0"
                            .to_string(),
                    );
                }
            }
        }
        if !self.identity.provider_present {
            if !self.booleans.all_unknown() {
                return Err(
                    "absent provider snapshot must preserve unknown (None) for all unobserved booleans"
                        .to_string(),
                );
            }
            if self.ui_node_count != 0 || !self.ui_tree_nodes.is_empty() {
                return Err(
                    "absent provider snapshot must not claim non-zero UI tree nodes".to_string(),
                );
            }
            if self.zone.is_some()
                || self.position.is_some()
                || self.yaw_rad.is_some()
                || self.active_ui_prompt.is_some()
                || self.inventory.is_some()
                || self.tracked_quest.is_some()
                || self.observed_vitals.is_some()
            {
                return Err(
                    "absent provider snapshot must not claim zone, pose, UI prompt, tracked quest, or vitals values"
                        .to_string(),
                );
            }
        }
        Ok(())
    }
}

/// Receipt emitted by Rust upon accepting an [`AdapterInternalSnapshot`] into the data store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataIngestionReceipt {
    pub identity: ObservationIdentity,
    pub context_revision: u64,
    pub server_sequence: u64,
    pub observed_booleans: ObservedContextBooleans,
    pub ui_node_count: usize,
    pub subscribers_notified: usize,
}

/// Readback receipt constructed by a downstream subscriber from a delivered
/// [`CategorizedDataSnapshot`], carrying the same [`ObservationIdentity`] and tri-state
/// [`ObservedContextBooleans`] for end-to-end data-flow verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriberReadbackReceipt {
    pub subscriber_id: String,
    pub identity: ObservationIdentity,
    pub context_revision: u64,
    pub snapshot_sequence: u64,
    pub observed_booleans: ObservedContextBooleans,
    pub ui_node_count: usize,
}

impl SubscriberReadbackReceipt {
    /// Returns `true` when this subscriber readback carries the exact same observation identity,
    /// context revision, tri-state booleans, and UI node count as `ingestion`.
    pub fn matches_ingestion(&self, ingestion: &DataIngestionReceipt) -> bool {
        self.identity == ingestion.identity
            && self.context_revision == ingestion.context_revision
            && self.observed_booleans == ingestion.observed_booleans
            && self.ui_node_count == ingestion.ui_node_count
    }
}

/// Domain 1 (`Context`): Live scene, zone, pose, and active UI prompt observations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextDomainState {
    pub revision: u64,
    pub transition_epoch: u64,
    pub observed_ms: f64,
    pub loading: bool,
    pub grounded: bool,
    pub zone: String,
    pub position: Option<[f64; 3]>,
    pub yaw_rad: f64,
    pub in_combat: bool,
    pub in_dungeon_instance: bool,
    pub dialogue_open: bool,
    pub tutorial_active: bool,
    pub tutorial_prompt_id: Option<String>,
    pub active_ui_prompt: Option<String>,
    pub silver_chest_open: bool,
    pub fishing_pond_active: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub meta_tags: Vec<String>,
    pub sensor_vote_state: Option<String>,
    /// Non-empty `replay::<session_id>` namespace when facts originate from a recorded encounter.
    #[serde(default)]
    pub replay_namespace: Option<String>,
    /// Serialized [`crate::recording_env::NeutralRecordedObservation`] payload for replay subscribers.
    #[serde(default)]
    pub recorded_observation_json: Option<String>,
    /// Observation identity of the most recently ingested [`AdapterInternalSnapshot`], if any.
    #[serde(default)]
    pub observation_identity: Option<ObservationIdentity>,
    /// Tri-state observed booleans preserving `None` for unobserved signals.
    #[serde(default)]
    pub observed_booleans: ObservedContextBooleans,
    /// Number of internal UI-tree nodes reported in the last adapter snapshot.
    #[serde(default)]
    pub ui_node_count: usize,
    /// Tri-state observed heading in radians (`None` when omitted or provider absent,
    /// distinguishing an unobserved heading from an observed `0.0` rad heading).
    #[serde(default)]
    pub observed_yaw_rad: Option<f64>,
    /// Most recent provenance-tagged tracked quest/journal observation (`None` when unobserved).
    #[serde(default)]
    pub tracked_quest: Option<ObservedQuestJournal>,
    #[serde(default)]
    pub inventory: Option<InventoryObservation>,
    #[serde(default)]
    pub inventory_source: Option<ObservationIdentity>,
    /// Optional advisory menu transcription observation published by `menu_vlm::publish_advisory`.
    #[serde(default)]
    pub menu_text_observation: Option<serde_json::Value>,
}

impl Default for ContextDomainState {
    fn default() -> Self {
        Self {
            revision: 0,
            transition_epoch: 1,
            observed_ms: 0.0,
            loading: false,
            grounded: false,
            zone: "Unknown".to_string(),
            position: None,
            yaw_rad: 0.0,
            in_combat: false,
            in_dungeon_instance: false,
            dialogue_open: false,
            tutorial_active: false,
            tutorial_prompt_id: None,
            active_ui_prompt: None,
            silver_chest_open: false,
            fishing_pond_active: false,
            meta_tags: Vec::new(),
            sensor_vote_state: None,
            replay_namespace: None,
            recorded_observation_json: None,
            observation_identity: None,
            observed_booleans: ObservedContextBooleans::default(),
            ui_node_count: 0,
            observed_yaw_rad: None,
            tracked_quest: None,
            inventory: None,
            inventory_source: None,
            menu_text_observation: None,
        }
    }
}

/// Domain 2 (`Knowledge`): Seeded & distilled world topology, combat rules, and synthesized cards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnowledgeDomainState {
    pub revision: u64,
    pub game_id: String,
    pub pack_version: u32,
    pub world_topology_json: Option<String>,
    pub combat_knowledge_json: Option<String>,
    #[serde(default)]
    pub quest_anchors_json: Option<String>,
    #[serde(default)]
    pub activity_catalog_json: Option<String>,
    #[serde(default)]
    pub fishing_catalog_json: Option<String>,
    #[serde(default)]
    pub pet_and_chest_catalog_json: Option<String>,
    #[serde(default)]
    pub gardening_and_bazaar_catalog_json: Option<String>,
    pub synthesized_cards_json: Option<String>,
    pub anchor_count: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub distilled_anchors: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub distilled_encounters: Vec<String>,
}

impl Default for KnowledgeDomainState {
    fn default() -> Self {
        Self {
            revision: 0,
            game_id: "wizard101".to_string(),
            pack_version: 1,
            world_topology_json: None,
            combat_knowledge_json: None,
            quest_anchors_json: None,
            activity_catalog_json: None,
            fishing_catalog_json: None,
            pet_and_chest_catalog_json: None,
            gardening_and_bazaar_catalog_json: None,
            synthesized_cards_json: None,
            anchor_count: 0,
            distilled_anchors: Vec::new(),
            distilled_encounters: Vec::new(),
        }
    }
}

/// Domain 3 (`Intent`): Quest objective, progression stage, maintenance detours, and dungeon plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntentDomainState {
    pub revision: u64,
    pub progression_stage: String,
    pub active_quest_objective: Option<String>,
    pub active_quest_zone: Option<String>,
    pub active_quest_target: Option<String>,
    pub active_quest_action: Option<String>,
    pub active_milestone: Option<String>,
    pub target_deck_tag: String,
    pub target_enemy_school: Option<String>,
    pub in_maintenance_detour: bool,
    pub detour_origin_zone: Option<String>,
    pub detour_origin_xyz: Option<[f64; 3]>,
    pub detour_mark_placed: bool,
    pub detour_reason: Option<String>,
    pub active_dungeon_name: Option<String>,
    pub current_dungeon_floor: u32,
    pub total_dungeon_floors: u32,
    pub current_dungeon_floor_cleared: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocked_navigation_edges: Vec<(String, String)>,
    pub consecutive_nav_stalls: u32,
}

impl Default for IntentDomainState {
    fn default() -> Self {
        Self {
            revision: 0,
            progression_stage: "Arc1WizardCityToDragonspyre".to_string(),
            active_quest_objective: None,
            active_quest_zone: None,
            active_quest_target: None,
            active_quest_action: None,
            active_milestone: None,
            target_deck_tag: "MobAoE".to_string(),
            target_enemy_school: None,
            in_maintenance_detour: false,
            detour_origin_zone: None,
            detour_origin_xyz: None,
            detour_mark_placed: false,
            detour_reason: None,
            active_dungeon_name: None,
            current_dungeon_floor: 0,
            total_dungeon_floors: 1,
            current_dungeon_floor_cleared: false,
            blocked_navigation_edges: Vec::new(),
            consecutive_nav_stalls: 0,
        }
    }
}

/// Tri-state observed HUD vitals preserving `None` (unknown) when a globe/bar is absent
/// or obscured so `ResourcesDomainState` never retains stale numbers after the HUD disappears.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservedResourceVitals {
    pub health_ratio: Option<f64>,
    pub mana_ratio: Option<f64>,
    pub energy_ratio: Option<f64>,
}

impl ObservedResourceVitals {
    /// Returns `true` when every vital ratio is unknown (`None`).
    pub const fn all_unknown(&self) -> bool {
        self.health_ratio.is_none() && self.mana_ratio.is_none() && self.energy_ratio.is_none()
    }
}

/// Domain 4 (`Resources`): Character vitals, energy, currency, bag capacity, stats, and cooldowns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourcesDomainState {
    pub revision: u64,
    pub wizard_school: String,
    pub wizard_level: u32,
    pub health_ratio: f64,
    pub mana_ratio: f64,
    /// Tri-state observed vital ratios (`None` when unobserved or after HUD disappears).
    #[serde(default)]
    pub observed_vitals: ObservedResourceVitals,
    /// Observation identity linking `observed_vitals` to the capture/adapter frame that produced
    /// or cleared them (`None` when vitals were published without frame provenance).
    #[serde(default)]
    pub observation_identity: Option<ObservationIdentity>,
    pub energy_current: u32,
    pub energy_max: u32,
    pub potions: u32,
    pub gold_current: u32,
    pub gold_max: u32,
    pub backpack_used: u32,
    pub backpack_max: u32,
    pub gear_damage_bonus: f64,
    pub resist_percent: f64,
    pub pierce_percent: f64,
    pub critical_rating: f64,
    pub has_feint_trained: bool,
    pub has_sky_iron_hasta: bool,
    pub highest_sun_enchant_bonus: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub completed_milestones: Vec<String>,
    pub home_teleport_ready: bool,
    pub commons_teleport_ready: bool,
    pub sigil_remaining_sec: f64,
    pub active_deck_tag: String,
    pub active_deck_card_count: u32,
}

impl Default for ResourcesDomainState {
    fn default() -> Self {
        Self {
            revision: 0,
            wizard_school: "Fire".to_string(),
            wizard_level: 1,
            health_ratio: 1.0,
            mana_ratio: 1.0,
            observed_vitals: ObservedResourceVitals::default(),
            observation_identity: None,
            energy_current: 0,
            energy_max: 100,
            potions: 0,
            gold_current: 0,
            gold_max: 50_000,
            backpack_used: 0,
            backpack_max: 80,
            gear_damage_bonus: 0.0,
            resist_percent: 0.0,
            pierce_percent: 0.0,
            critical_rating: 0.0,
            has_feint_trained: false,
            has_sky_iron_hasta: false,
            highest_sun_enchant_bonus: 0,
            completed_milestones: Vec::new(),
            home_teleport_ready: true,
            commons_teleport_ready: true,
            sigil_remaining_sec: 0.0,
            active_deck_tag: "MobAoE".to_string(),
            active_deck_card_count: 0,
        }
    }
}

/// Domain 5 (`Actions`): Capabilities, active operation, input lease/latches, and last receipt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionsDomainState {
    pub revision: u64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub registered_capabilities: Vec<String>,
    pub active_operation_id: Option<String>,
    pub active_action_kind: Option<String>,
    pub active_proposal_id: Option<String>,
    pub active_target_id: Option<String>,
    pub input_lease_held: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub held_keys: Vec<u32>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub held_buttons: Vec<u8>,
    pub latches_clean: bool,
    pub last_receipt_id: Option<String>,
    pub last_receipt_action: Option<String>,
    pub last_receipt_accepted: bool,
    pub last_receipt_released: bool,
    pub last_receipt_summary: Option<String>,
}

impl Default for ActionsDomainState {
    fn default() -> Self {
        Self {
            revision: 0,
            registered_capabilities: Vec::new(),
            active_operation_id: None,
            active_action_kind: None,
            active_proposal_id: None,
            active_target_id: None,
            input_lease_held: false,
            held_keys: Vec::new(),
            held_buttons: Vec::new(),
            latches_clean: true,
            last_receipt_id: None,
            last_receipt_action: None,
            last_receipt_accepted: false,
            last_receipt_released: false,
            last_receipt_summary: None,
        }
    }
}

/// Domain 6 (`Governance`): Operating mode, dispatch supervisor gate, recovery, and safety policy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GovernanceDomainState {
    pub revision: u64,
    pub operating_mode: String,
    pub dispatch_state: String,
    pub pause_trigger: String,
    pub may_dispatch: bool,
    pub explicit_latch: bool,
    pub quiet_elapsed_ms: f64,
    pub countdown_remaining_ms: f64,
    pub recovery_required: bool,
    pub recovery_phase: String,
    pub crown_prompts_blocked: u32,
    pub snack_feeding_authorized: bool,
    pub allow_backend_memory_reads: bool,
    pub allow_backend_hooks: bool,
}

impl Default for GovernanceDomainState {
    fn default() -> Self {
        Self {
            revision: 0,
            operating_mode: "Normal".to_string(),
            dispatch_state: "Idle".to_string(),
            pause_trigger: "None".to_string(),
            may_dispatch: false,
            explicit_latch: false,
            quiet_elapsed_ms: 0.0,
            countdown_remaining_ms: 0.0,
            recovery_required: false,
            recovery_phase: "IdleVerified".to_string(),
            crown_prompts_blocked: 0,
            snack_feeding_authorized: false,
            allow_backend_memory_reads: false,
            allow_backend_hooks: false,
        }
    }
}

/// Topic-filtered snapshot emitted to subscribers and loopback/FFI consumers.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CategorizedDataSnapshot {
    pub sequence: u64,
    pub topic_mask: u32,
    pub context: Option<ContextDomainState>,
    pub knowledge: Option<KnowledgeDomainState>,
    pub intent: Option<IntentDomainState>,
    pub resources: Option<ResourcesDomainState>,
    pub actions: Option<ActionsDomainState>,
    pub governance: Option<GovernanceDomainState>,
}

impl CategorizedDataSnapshot {
    /// Builds a fail-closed [`SubscriberReadbackReceipt`] from the `Context` payload in this
    /// snapshot so downstream qualification can prove receipt of the exact [`ObservationIdentity`]
    /// ingested by Rust.
    ///
    /// Fails closed if `subscriber_id` is blank, `context` is absent, or `observation_identity`
    /// is missing/invalid.
    pub fn build_subscriber_readback(
        &self,
        subscriber_id: &str,
    ) -> Result<SubscriberReadbackReceipt, String> {
        if subscriber_id.trim().is_empty() {
            return Err("subscriber_id must not be empty".to_string());
        }
        let ctx = self
            .context
            .as_ref()
            .ok_or_else(|| "snapshot does not include Context domain".to_string())?;
        let identity = ctx
            .observation_identity
            .as_ref()
            .ok_or_else(|| "context snapshot has no observation_identity".to_string())?;
        identity.validate()?;
        Ok(SubscriberReadbackReceipt {
            subscriber_id: subscriber_id.to_string(),
            identity: identity.clone(),
            context_revision: ctx.revision,
            snapshot_sequence: self.sequence,
            observed_booleans: ctx.observed_booleans,
            ui_node_count: ctx.ui_node_count,
        })
    }
}

/// Upper bound on tracked ingestion targets. Past it the target with the oldest accepted capture
/// is forgotten, so the map cannot grow without limit as game clients restart.
const MAX_INGEST_TARGETS: usize = 64;

/// Upper bound on per-`(target, provider_id)` context slots kept for non-clobbering merges.
const MAX_PROVIDER_SLOTS: usize = 64;

/// A provider slot older than the incoming observation by more than this no longer contributes,
/// so a provider that stops publishing cannot keep its last zone or pose looking current.
/// Two seconds matches the job deck's fact freshness window (`freshnessSeconds`).
const MAX_PROVIDER_SLOT_AGE_MS: u64 = 2_000;

/// A target session is one game client: `(game_id, target_pid, target_hwnd)`. A restarted client
/// has a new process or window, so it starts a fresh ordering.
type IngestTarget = (String, Option<u32>, Option<u64>);

/// Central 6-domain store tracking monotonic `sequence` and per-domain `revision` counters.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CategorizedDataStore {
    sequence: u64,
    context: ContextDomainState,
    knowledge: KnowledgeDomainState,
    intent: IntentDomainState,
    resources: ResourcesDomainState,
    actions: ActionsDomainState,
    governance: GovernanceDomainState,
    /// Last accepted `(captured_ms, observation_id)` per target across whole-context snapshots
    /// and the newest accepted provider patch.
    #[serde(skip)]
    ingest_watermarks: BTreeMap<IngestTarget, (u64, String)>,
    /// Last accepted full-context [`Self::ingest_adapter_snapshot`] timestamp per target.
    /// Forms a monotonic barrier so partial patches captured before a full snapshot cannot
    /// resurrect stale state after the full snapshot cleared provider slots.
    #[serde(skip)]
    full_snapshot_watermarks: BTreeMap<IngestTarget, u64>,
    /// Last accepted `(captured_ms, observation_id)` per `(target, provider_id)` used by
    /// [`Self::ingest_provider_patch`] so a slower sibling provider captured slightly earlier
    /// than a faster provider on the same target is still accepted while per-provider ordering
    /// remains strictly monotonic.
    #[serde(skip)]
    provider_watermarks: BTreeMap<(IngestTarget, String), (u64, String)>,
    /// Latest live snapshot per `(target, provider_id)` used by [`Self::ingest_provider_patch`]
    /// so a partial sensor publication (e.g. OCR prompt) never wipes fields contributed by a
    /// sibling provider (e.g. memory pose/zone) for the same target.
    #[serde(skip)]
    provider_slots: BTreeMap<(IngestTarget, String), AdapterInternalSnapshot>,
    /// Highest accepted `tracked_quest.observed_ms` per target so a peer delivering a stale
    /// cached journal inside a newer envelope can never regress the resident journal clock.
    #[serde(skip)]
    journal_observed_watermarks: BTreeMap<IngestTarget, u64>,
    /// Prompt reported together with UI tree nodes by a provider other than the host's own screen
    /// sensors. The merged `ContextDomainState::active_ui_prompt` does not say which provider
    /// wrote it, so it cannot serve as a second view of what OCR read.
    #[serde(skip)]
    ui_tree_prompt: Option<(String, ObservationIdentity)>,
    /// The master module registry; the only source of `actions.registered_capabilities`.
    /// Rebuilt from compiled modules at start-up, never restored from a snapshot.
    #[serde(skip)]
    modules: MasterRegistry,
}

/// Provider ID prefix of the resident host's own screen sensors (OCR over captured frames).
pub const HOST_SENSOR_PROVIDER_PREFIX: &str = "rust-host-sensors:";

fn ui_tree_prompt_of(snapshot: &AdapterInternalSnapshot) -> Option<(String, ObservationIdentity)> {
    let identity = &snapshot.identity;
    if !identity.provider_present
        || snapshot.ui_node_count == 0
        || identity
            .provider_id
            .starts_with(HOST_SENSOR_PROVIDER_PREFIX)
    {
        return None;
    }
    snapshot
        .active_ui_prompt
        .clone()
        .map(|prompt| (prompt, identity.clone()))
}

impl CategorizedDataStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The newest UI-tree prompt and the observation that reported it, if any.
    pub fn ui_tree_prompt(&self) -> Option<(&str, &ObservationIdentity)> {
        self.ui_tree_prompt
            .as_ref()
            .map(|(prompt, identity)| (prompt.as_str(), identity))
    }

    pub fn publish_context(&mut self, mut next: ContextDomainState) -> u64 {
        self.sequence = self.sequence.saturating_add(1);
        next.revision = self.context.revision.saturating_add(1).max(next.revision);
        let rev = next.revision;
        self.context = next;
        rev
    }

    /// Ingests a validated [`AdapterInternalSnapshot`] into `ContextDomainState`.
    ///
    /// Preserves `None` (unknown) in `observed_booleans` for every unobserved flag and clears
    /// stale zone/pose/prompt/boolean observations when `snapshot.identity.provider_present`
    /// is `false`, preventing absent providers from fabricating `false` observations or leaking
    /// stale state from an earlier snapshot.
    ///
    /// Fails closed, changing nothing, on a repeated `observation_id` or a `captured_ms` that is
    /// not newer than the last accepted one for the same target.
    pub fn ingest_adapter_snapshot(
        &mut self,
        snapshot: &AdapterInternalSnapshot,
    ) -> Result<u64, String> {
        snapshot.validate()?;
        let identity = &snapshot.identity;
        let target: IngestTarget = (
            identity.game_id.clone(),
            identity.target_pid,
            identity.target_hwnd,
        );
        if let Some((last_ms, last_id)) = self.ingest_watermarks.get(&target) {
            if *last_id == identity.observation_id {
                return Err(alloc::format!(
                    "duplicate observation_id {last_id} for this target"
                ));
            }
            if identity.captured_ms <= *last_ms {
                return Err(alloc::format!(
                    "stale observation: captured_ms {} is not newer than {last_ms}",
                    identity.captured_ms
                ));
            }
        }
        // A whole-context snapshot replaces what the target's providers had contributed and sets
        // a monotonic barrier so older partial provider patches cannot resurrect cleared state.
        self.provider_slots.retain(|(t, _), _| t != &target);
        self.provider_watermarks.retain(|(t, _), _| t != &target);
        let mut next = self.context.clone();
        // A live observation must not keep an earlier recording's label or payload.
        next.replay_namespace = None;
        next.recorded_observation_json = None;
        next.observed_ms = snapshot.identity.captured_ms as f64;
        next.observation_identity = Some(snapshot.identity.clone());
        next.observed_booleans = snapshot.booleans;
        next.ui_node_count = snapshot.ui_node_count;
        next.inventory = snapshot.inventory.clone();
        next.inventory_source = snapshot
            .inventory
            .as_ref()
            .map(|_| snapshot.identity.clone());

        if snapshot.identity.provider_present {
            next.zone = snapshot
                .zone
                .clone()
                .unwrap_or_else(|| "Unknown".to_string());
            next.position = snapshot.position;
            next.observed_yaw_rad = snapshot.yaw_rad;
            next.yaw_rad = snapshot.yaw_rad.unwrap_or(0.0);
            next.active_ui_prompt = snapshot.active_ui_prompt.clone();
            match &snapshot.tracked_quest {
                Some(q) => {
                    let prev_wm = self
                        .journal_observed_watermarks
                        .get(&target)
                        .copied()
                        .unwrap_or(0);
                    let same_target_existing = self
                        .context
                        .observation_identity
                        .as_ref()
                        .is_some_and(|id| {
                            id.game_id == target.0
                                && id.target_pid == target.1
                                && id.target_hwnd == target.2
                        });
                    if prev_wm > 0 && q.observed_ms < prev_wm {
                        // Stale cached journal below this target's monotonic journal clock floor:
                        // preserve an already-fresher same-target journal when still active, or
                        // fail closed (`None`) after a target switch / cleared journal rather than
                        // resurrecting stale stage state.
                        next.tracked_quest = if same_target_existing {
                            self.context.tracked_quest.clone()
                        } else {
                            None
                        };
                    } else {
                        next.tracked_quest = Some(q.clone());
                        if q.observed_ms > 0 {
                            self.remember_journal_watermark(target.clone(), q.observed_ms);
                        }
                    }
                }
                None => {
                    next.tracked_quest = None;
                }
            }
            if let Some(vitals) = snapshot.observed_vitals {
                let _ = self.publish_observed_vitals_with_identity(
                    Some(identity.clone()),
                    vitals.health_ratio,
                    vitals.mana_ratio,
                    vitals.energy_ratio,
                );
            }
            // Legacy non-optional booleans reflect observed values when present and default
            // to false when unknown; callers requiring unknown-vs-false distinction MUST read
            // `observed_booleans`.
            next.loading = snapshot.booleans.loading.unwrap_or(false);
            next.grounded = snapshot.booleans.grounded.unwrap_or(false);
            next.in_combat = snapshot.booleans.in_combat.unwrap_or(false);
            next.in_dungeon_instance = snapshot.booleans.in_dungeon_instance.unwrap_or(false);
            next.dialogue_open = snapshot.booleans.dialogue_open.unwrap_or(false);
            next.tutorial_active = snapshot.booleans.tutorial_active.unwrap_or(false);
            next.silver_chest_open = snapshot.booleans.silver_chest_open.unwrap_or(false);
            next.fishing_pond_active = snapshot.booleans.fishing_pond_active.unwrap_or(false);
        } else {
            next.zone = "Unknown".to_string();
            next.position = None;
            next.observed_yaw_rad = None;
            next.yaw_rad = 0.0;
            next.active_ui_prompt = None;
            next.tracked_quest = None;
            next.observed_booleans = ObservedContextBooleans::default();
            next.ui_node_count = 0;
            next.loading = false;
            next.grounded = false;
            next.in_combat = false;
            next.in_dungeon_instance = false;
            next.dialogue_open = false;
            next.tutorial_active = false;
            next.silver_chest_open = false;
            next.fishing_pond_active = false;
            // Clear observed vitals when an absent-provider snapshot arrives for the same target
            // (or untargeted vitals) so Resources does not keep stale observed ratios after the
            // HUD disappears, while never letting an unrelated target/inline call clear another
            // window's captured vitals.
            if !self.resources.observed_vitals.all_unknown()
                && self.resources_vitals_owned_by_target(&target)
            {
                let mut cleared_res = self.resources.clone();
                cleared_res.observed_vitals = ObservedResourceVitals::default();
                cleared_res.observation_identity = Some(identity.clone());
                let _ = self.publish_resources(cleared_res);
            }
        }

        self.full_snapshot_watermarks
            .insert(target.clone(), identity.captured_ms);
        if self.full_snapshot_watermarks.len() > MAX_INGEST_TARGETS {
            let oldest = self
                .full_snapshot_watermarks
                .iter()
                .min_by_key(|(_, ms)| **ms)
                .map(|(key, _)| key.clone());
            if let Some(key) = oldest {
                self.full_snapshot_watermarks.remove(&key);
            }
        }
        self.remember_watermark(target, identity);
        self.ui_tree_prompt = ui_tree_prompt_of(snapshot);

        Ok(self.publish_context(next))
    }

    /// Publishes tri-state observed HUD vitals (`Some(0.0..=1.0)` when measured, `None` when
    /// absent/unknown) so `ResourcesDomainState` distinguishes unknown vitals from stale numbers.
    pub fn publish_observed_vitals(
        &mut self,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        energy_ratio: Option<f64>,
    ) -> u64 {
        self.publish_observed_vitals_with_identity(None, health_ratio, mana_ratio, energy_ratio)
    }

    /// Publishes tri-state observed HUD vitals paired with an optional [`ObservationIdentity`]
    /// linking `ResourcesDomainState` back to the capture/adapter observation that measured or
    /// cleared the vitals.
    pub fn publish_observed_vitals_with_identity(
        &mut self,
        identity: Option<ObservationIdentity>,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        energy_ratio: Option<f64>,
    ) -> u64 {
        let norm = |v: Option<f64>| v.filter(|x| x.is_finite()).map(|x| x.clamp(0.0, 1.0));
        let observed = ObservedResourceVitals {
            health_ratio: norm(health_ratio),
            mana_ratio: norm(mana_ratio),
            energy_ratio: norm(energy_ratio),
        };
        let mut next = self.resources.clone();
        next.observed_vitals = observed;
        next.observation_identity = identity;
        if let Some(hr) = observed.health_ratio {
            next.health_ratio = hr;
        }
        if let Some(mr) = observed.mana_ratio {
            next.mana_ratio = mr;
        }
        self.publish_resources(next)
    }

    /// Non-clobbering per-provider ingestion into `ContextDomainState`: enforces per-`(target,
    /// provider_id)` monotonic ordering (allowing a slower sibling provider captured slightly
    /// earlier within [`MAX_PROVIDER_SLOT_AGE_MS`] to merge cleanly without rejection), enforces
    /// full-snapshot barriers, and keeps each `provider_id` in its own bounded slot for `target`
    /// so a partial sensor publication (e.g. OCR prompt) never overwrites fields supplied by a
    /// sibling provider (e.g. pose/zone/combat) on the same target.
    ///
    /// When `snapshot.identity.provider_present == false`, removes ONLY that provider's slot
    /// and recomputes the merged context from any remaining live providers for `target` (or
    /// clears to all-unknown if no live provider remains).
    pub fn ingest_provider_patch(
        &mut self,
        snapshot: &AdapterInternalSnapshot,
    ) -> Result<u64, String> {
        snapshot.validate()?;
        let identity = &snapshot.identity;
        let target: IngestTarget = (
            identity.game_id.clone(),
            identity.target_pid,
            identity.target_hwnd,
        );
        let slot_key = (target.clone(), identity.provider_id.clone());

        if let Some((last_ms, last_id)) = self.provider_watermarks.get(&slot_key) {
            if *last_id == identity.observation_id {
                return Err(alloc::format!(
                    "duplicate observation_id {last_id} for this target and provider"
                ));
            }
            if identity.captured_ms <= *last_ms {
                return Err(alloc::format!(
                    "stale observation: captured_ms {} is not newer than provider watermark {last_ms}",
                    identity.captured_ms
                ));
            }
        }
        if let Some(barrier_ms) = self.full_snapshot_watermarks.get(&target) {
            if identity.captured_ms <= *barrier_ms {
                return Err(alloc::format!(
                    "stale observation: captured_ms {} is not newer than full-snapshot barrier {barrier_ms}",
                    identity.captured_ms
                ));
            }
        }
        if let Some((target_ms, target_id)) = self.ingest_watermarks.get(&target) {
            if *target_id == identity.observation_id {
                return Err(alloc::format!(
                    "duplicate observation_id {target_id} for this target"
                ));
            }
            if target_ms.saturating_sub(identity.captured_ms) > MAX_PROVIDER_SLOT_AGE_MS {
                return Err(alloc::format!(
                    "stale observation: captured_ms {} lags target watermark {target_ms} beyond freshness window",
                    identity.captured_ms
                ));
            }
        }

        if identity.provider_present {
            self.provider_slots
                .insert(slot_key.clone(), snapshot.clone());
            if self.provider_slots.len() > MAX_PROVIDER_SLOTS {
                let oldest = self
                    .provider_slots
                    .iter()
                    .min_by_key(|(_, snap)| snap.identity.captured_ms)
                    .map(|(k, _)| k.clone());
                if let Some(k) = oldest {
                    self.provider_slots.remove(&k);
                }
            }
        } else {
            self.provider_slots.remove(&slot_key);
        }

        let reference_ms = self
            .ingest_watermarks
            .get(&target)
            .map(|(ms, _)| (*ms).max(identity.captured_ms))
            .unwrap_or(identity.captured_ms);
        self.provider_slots.retain(|(t, _), slot| {
            t != &target
                || reference_ms.saturating_sub(slot.identity.captured_ms)
                    <= MAX_PROVIDER_SLOT_AGE_MS
        });

        // Merge all active providers for `target` in chronological order (newest wins per field).
        let mut active: Vec<&AdapterInternalSnapshot> = self
            .provider_slots
            .iter()
            .filter(|((t, _), _)| t == &target)
            .map(|(_, s)| s)
            .collect();
        active.sort_by(|a, b| {
            a.identity
                .captured_ms
                .cmp(&b.identity.captured_ms)
                .then_with(|| a.identity.provider_id.cmp(&b.identity.provider_id))
        });

        let mut next = ContextDomainState {
            revision: self.context.revision,
            transition_epoch: self.context.transition_epoch,
            observed_ms: reference_ms as f64,
            observation_identity: Some(identity.clone()),
            ..ContextDomainState::default()
        };

        let journal_watermark = self
            .journal_observed_watermarks
            .get(&target)
            .copied()
            .unwrap_or(0);
        let mut best_journal: Option<((u64, u64, &str, &str), &ObservedQuestJournal)> = None;
        let mut any_vitals_provider = false;
        let mut merged_vitals = ObservedResourceVitals::default();
        let mut vitals_identity: Option<ObservationIdentity> = None;

        for src in &active {
            if let Some(z) = &src.zone {
                next.zone = z.clone();
            }
            if let Some(p) = src.position {
                next.position = Some(p);
            }
            if let Some(y) = src.yaw_rad {
                next.observed_yaw_rad = Some(y);
                next.yaw_rad = y;
            }
            if let Some(prompt) = &src.active_ui_prompt {
                next.active_ui_prompt = Some(prompt.clone());
            }
            if let Some(inv) = &src.inventory {
                next.inventory = Some(inv.clone());
                next.inventory_source = Some(src.identity.clone());
            }
            if let Some(quest) = &src.tracked_quest {
                // Choose eligible same-target journal strictly by its own `observed_ms` (never
                // allowing an older cached journal wrapped in a newer envelope to regress the
                // journal clock), with deterministic total-order tie breaking.
                if journal_watermark == 0 || quest.observed_ms >= journal_watermark {
                    let rank = (
                        quest.observed_ms,
                        src.identity.captured_ms,
                        src.identity.provider_id.as_str(),
                        src.identity.observation_id.as_str(),
                    );
                    if best_journal.is_none_or(|(best_rank, _)| rank > best_rank) {
                        best_journal = Some((rank, quest));
                    }
                }
            }
            if let Some(v) = src.observed_vitals {
                any_vitals_provider = true;
                vitals_identity = Some(src.identity.clone());
                if let Some(hr) = v.health_ratio {
                    merged_vitals.health_ratio = Some(hr);
                }
                if let Some(mr) = v.mana_ratio {
                    merged_vitals.mana_ratio = Some(mr);
                }
                if let Some(er) = v.energy_ratio {
                    merged_vitals.energy_ratio = Some(er);
                }
            }
            if src.ui_node_count > 0 {
                next.ui_node_count = src.ui_node_count;
            }
            if let Some(v) = src.booleans.loading {
                next.observed_booleans.loading = Some(v);
                next.loading = v;
            }
            if let Some(v) = src.booleans.grounded {
                next.observed_booleans.grounded = Some(v);
                next.grounded = v;
            }
            if let Some(v) = src.booleans.in_combat {
                next.observed_booleans.in_combat = Some(v);
                next.in_combat = v;
            }
            if let Some(v) = src.booleans.in_dungeon_instance {
                next.observed_booleans.in_dungeon_instance = Some(v);
                next.in_dungeon_instance = v;
            }
            if let Some(v) = src.booleans.dialogue_open {
                next.observed_booleans.dialogue_open = Some(v);
                next.dialogue_open = v;
            }
            if let Some(v) = src.booleans.tutorial_active {
                next.observed_booleans.tutorial_active = Some(v);
                next.tutorial_active = v;
            }
            if let Some(v) = src.booleans.silver_chest_open {
                next.observed_booleans.silver_chest_open = Some(v);
                next.silver_chest_open = v;
            }
            if let Some(v) = src.booleans.fishing_pond_active {
                next.observed_booleans.fishing_pond_active = Some(v);
                next.fishing_pond_active = v;
            }
        }
        let active_is_empty = active.is_empty();
        let ui_tree_prompt = active.iter().rev().find_map(|s| ui_tree_prompt_of(s));
        let winning_journal = best_journal.map(|(_, q)| q.clone());
        drop(active);
        self.ui_tree_prompt = ui_tree_prompt;
        if let Some(winning_quest) = winning_journal {
            let winning_ms = winning_quest.observed_ms;
            next.tracked_quest = Some(winning_quest);
            if winning_ms > 0 {
                self.remember_journal_watermark(target.clone(), winning_ms);
            }
        }

        if any_vitals_provider {
            let _ = self.publish_observed_vitals_with_identity(
                vitals_identity,
                merged_vitals.health_ratio,
                merged_vitals.mana_ratio,
                merged_vitals.energy_ratio,
            );
        }

        let removed_vitals_owner = !identity.provider_present
            && !any_vitals_provider
            && self
                .resources
                .observation_identity
                .as_ref()
                .is_some_and(|res_id| {
                    res_id.game_id == target.0
                        && res_id.target_pid == target.1
                        && res_id.target_hwnd == target.2
                        && res_id.provider_id == identity.provider_id
                });
        if (active_is_empty || removed_vitals_owner)
            && !self.resources.observed_vitals.all_unknown()
            && self.resources_vitals_owned_by_target(&target)
        {
            let mut cleared_res = self.resources.clone();
            cleared_res.observed_vitals = ObservedResourceVitals::default();
            cleared_res.observation_identity = Some(identity.clone());
            let _ = self.publish_resources(cleared_res);
        }

        self.remember_provider_watermark(slot_key, identity);
        if self
            .ingest_watermarks
            .get(&target)
            .is_none_or(|(ms, _)| identity.captured_ms >= *ms)
        {
            self.remember_watermark(target, identity);
        }
        Ok(self.publish_context(next))
    }

    /// Restore ordering metadata on resident startup without publishing old facts or revisions.
    pub fn restore_ingest_watermark(
        &mut self,
        identity: &ObservationIdentity,
    ) -> Result<(), String> {
        identity.validate()?;
        let target = (
            identity.game_id.clone(),
            identity.target_pid,
            identity.target_hwnd,
        );
        let slot_key = (target.clone(), identity.provider_id.clone());
        if self
            .provider_watermarks
            .get(&slot_key)
            .is_none_or(|(ms, _)| *ms < identity.captured_ms)
        {
            self.remember_provider_watermark(slot_key, identity);
        }
        if self
            .ingest_watermarks
            .get(&target)
            .is_none_or(|(ms, _)| *ms < identity.captured_ms)
        {
            self.remember_watermark(target, identity);
        }
        Ok(())
    }

    fn resources_vitals_owned_by_target(&self, target: &IngestTarget) -> bool {
        match &self.resources.observation_identity {
            None => true,
            Some(res_id) => {
                res_id.game_id == target.0
                    && res_id.target_pid == target.1
                    && res_id.target_hwnd == target.2
            }
        }
    }

    fn remember_provider_watermark(
        &mut self,
        slot_key: (IngestTarget, String),
        identity: &ObservationIdentity,
    ) {
        self.provider_watermarks.insert(
            slot_key,
            (identity.captured_ms, identity.observation_id.clone()),
        );
        if self.provider_watermarks.len() > MAX_PROVIDER_SLOTS {
            let oldest = self
                .provider_watermarks
                .iter()
                .min_by_key(|(_, (ms, _))| *ms)
                .map(|(key, _)| key.clone());
            if let Some(key) = oldest {
                self.provider_watermarks.remove(&key);
            }
        }
    }

    fn remember_journal_watermark(&mut self, target: IngestTarget, observed_ms: u64) {
        let entry = self
            .journal_observed_watermarks
            .entry(target)
            .or_insert(observed_ms);
        if observed_ms > *entry {
            *entry = observed_ms;
        }
        if self.journal_observed_watermarks.len() > MAX_INGEST_TARGETS {
            let oldest = self
                .journal_observed_watermarks
                .iter()
                .min_by_key(|(_, ms)| **ms)
                .map(|(key, _)| key.clone());
            if let Some(key) = oldest {
                self.journal_observed_watermarks.remove(&key);
            }
        }
    }

    fn remember_watermark(&mut self, target: IngestTarget, identity: &ObservationIdentity) {
        self.ingest_watermarks.insert(
            target,
            (identity.captured_ms, identity.observation_id.clone()),
        );
        if self.ingest_watermarks.len() > MAX_INGEST_TARGETS {
            let oldest = self
                .ingest_watermarks
                .iter()
                .min_by_key(|(_, (ms, _))| *ms)
                .map(|(key, _)| key.clone());
            if let Some(key) = oldest {
                self.ingest_watermarks.remove(&key);
            }
        }
    }

    /// Publishes a synchronized [`crate::recording_env::NeutralRecordedObservation`] through
    /// normal `DataTopic::Context` subscriptions while locking `GovernanceDomainState` to
    /// read-only replay (`may_dispatch = false`) so replay facts can never dispatch physical input.
    pub fn publish_recorded_observation(
        &mut self,
        obs: &crate::recording_env::NeutralRecordedObservation,
    ) -> Result<u64, String> {
        let ns = obs.replay_namespace.as_str();
        if !ns.starts_with(crate::recording_env::REPLAY_NAMESPACE_PREFIX)
            || obs.replay_namespace.allows_physical_dispatch()
        {
            return Err(
                "recorded observation must carry a non-dispatchable replay:: namespace".to_string(),
            );
        }
        let encoded = serde_json::to_string(obs)
            .map_err(|e| alloc::format!("serialize NeutralRecordedObservation: {e}"))?;
        // Start empty: live zone, pose, prompt and identity must not appear under a replay label.
        self.provider_slots.clear();
        self.ui_tree_prompt = None;
        let mut next_ctx = ContextDomainState::default();
        next_ctx.observed_ms = obs.clock.virtual_time_ms as f64;
        next_ctx.in_combat = obs.in_combat.unwrap_or(false);
        next_ctx.observed_booleans.in_combat = obs.in_combat;
        next_ctx.replay_namespace = Some(ns.to_string());
        next_ctx.recorded_observation_json = Some(encoded);
        let rev = self.publish_context(next_ctx);

        let mut next_gov = self.governance.clone();
        next_gov.operating_mode = "ReplayReadOnly".to_string();
        next_gov.dispatch_state = "ReplayBlocked".to_string();
        next_gov.may_dispatch = false;
        self.sequence = self.sequence.saturating_add(1);
        next_gov.revision = self.governance.revision.saturating_add(1);
        self.governance = next_gov;
        Ok(rev)
    }

    pub fn publish_knowledge(&mut self, mut next: KnowledgeDomainState) -> u64 {
        self.sequence = self.sequence.saturating_add(1);
        next.revision = self.knowledge.revision.saturating_add(1).max(next.revision);
        let rev = next.revision;
        self.knowledge = next;
        rev
    }

    pub fn publish_intent(&mut self, mut next: IntentDomainState) -> u64 {
        self.sequence = self.sequence.saturating_add(1);
        next.revision = self.intent.revision.saturating_add(1).max(next.revision);
        let rev = next.revision;
        self.intent = next;
        rev
    }

    pub fn publish_resources(&mut self, mut next: ResourcesDomainState) -> u64 {
        self.sequence = self.sequence.saturating_add(1);
        next.revision = self.resources.revision.saturating_add(1).max(next.revision);
        let rev = next.revision;
        self.resources = next;
        rev
    }

    /// A store whose registry already holds `stack`. Nothing has been published, so `sequence`
    /// and revisions stay at zero.
    pub fn with_modules(stack: &[&'static ModuleRegistry]) -> Result<Self, RegistryError> {
        let mut store = Self::new();
        store.modules.register(stack)?;
        store.actions.registered_capabilities = store.modules.capabilities();
        Ok(store)
    }

    /// Stacks module registries into the master registry and publishes the capability list.
    pub fn register_modules(
        &mut self,
        stack: &[&'static ModuleRegistry],
    ) -> Result<u64, RegistryError> {
        self.modules.register(stack)?;
        Ok(self.publish_actions(self.actions.clone()))
    }

    /// Removes one module's registry and publishes the capability list.
    pub fn unregister_module(&mut self, module: &str) -> bool {
        let removed = self.modules.unregister(module);
        if removed {
            self.publish_actions(self.actions.clone());
        }
        removed
    }

    /// The master registry.
    pub fn modules(&self) -> &MasterRegistry {
        &self.modules
    }

    pub fn publish_actions(&mut self, mut next: ActionsDomainState) -> u64 {
        next.registered_capabilities = self.modules.capabilities();
        self.sequence = self.sequence.saturating_add(1);
        next.revision = self.actions.revision.saturating_add(1).max(next.revision);
        let rev = next.revision;
        self.actions = next;
        rev
    }

    pub fn publish_governance(&mut self, mut next: GovernanceDomainState) -> u64 {
        self.sequence = self.sequence.saturating_add(1);
        next.revision = self
            .governance
            .revision
            .saturating_add(1)
            .max(next.revision);
        let rev = next.revision;
        self.governance = next;
        rev
    }

    pub fn snapshot_filtered(&self, mask: DataTopicMask) -> CategorizedDataSnapshot {
        let clamped = DataTopicMask::from_u32(mask.0);
        CategorizedDataSnapshot {
            sequence: self.sequence,
            topic_mask: clamped.0,
            context: clamped
                .contains(DataTopic::Context)
                .then(|| self.context.clone()),
            knowledge: clamped
                .contains(DataTopic::Knowledge)
                .then(|| self.knowledge.clone()),
            intent: clamped
                .contains(DataTopic::Intent)
                .then(|| self.intent.clone()),
            resources: clamped
                .contains(DataTopic::Resources)
                .then(|| self.resources.clone()),
            actions: clamped
                .contains(DataTopic::Actions)
                .then(|| self.actions.clone()),
            governance: clamped
                .contains(DataTopic::Governance)
                .then(|| self.governance.clone()),
        }
    }

    pub fn context(&self) -> &ContextDomainState {
        &self.context
    }

    pub fn knowledge(&self) -> &KnowledgeDomainState {
        &self.knowledge
    }

    pub fn intent(&self) -> &IntentDomainState {
        &self.intent
    }

    pub fn resources(&self) -> &ResourcesDomainState {
        &self.resources
    }

    pub fn actions(&self) -> &ActionsDomainState {
        &self.actions
    }

    pub fn governance(&self) -> &GovernanceDomainState {
        &self.governance
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_inventory_distinguishes_empty_unknown_and_invalid() {
        let mut inv = InventoryObservation {
            container_id: "hotbar".into(),
            capacity: 9,
            selected_slot: None,
            slots: alloc::vec![InventorySlotObservation {
                index: 0,
                item: None
            }],
        };
        assert!(inv.validate().is_ok());
        inv.slots.push(inv.slots[0].clone());
        assert!(inv.validate().is_err());
        inv.slots.pop();
        inv.slots[0].item = Some(ObservedInventoryItem {
            item_id: "minecraft:crafting_table".into(),
            count: Some(0),
        });
        assert!(inv.validate().is_err());
        inv.slots[0].item.as_mut().unwrap().count = None;
        assert!(inv.validate().is_ok());
        inv.selected_slot = Some(9);
        assert!(inv.validate().is_err());
        inv.selected_slot = None;
        let mut absent =
            AdapterInternalSnapshot::absent_provider("obs", "minecraft", "fixture", None, None, 1);
        assert!(absent.validate().is_ok());
        absent.inventory = Some(inv);
        assert!(absent.validate().is_err());
    }
    #[test]
    fn absent_provider_snapshot_preserves_unknown_booleans_and_clears_stale_context() {
        let mut store = CategorizedDataStore::new();

        let live = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "obs-live-1".to_string(),
                game_id: "wizard101".to_string(),
                provider_id: "w101-uia-memory".to_string(),
                provider_present: true,
                target_pid: Some(59852),
                target_hwnd: Some(1_888_684_710),
                captured_ms: 1_764_730_000_001,
            },
            zone: Some("WizardCity/WC_Hub".to_string()),
            position: Some([10.0, 20.0, 0.0]),
            yaw_rad: Some(1.25),
            booleans: ObservedContextBooleans {
                in_combat: Some(true),
                grounded: Some(true),
                ..ObservedContextBooleans::default()
            },
            active_ui_prompt: Some("Press X to Talk".to_string()),
            ui_node_count: 1,
            ui_tree_nodes: alloc::vec![AdapterUiTreeNode {
                node_id: "root/hud".to_string(),
                class_name: Some("Window".to_string()),
                label: Some("HUD".to_string()),
                visible: Some(true),
            }],
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        };
        let rev1 = store.ingest_adapter_snapshot(&live).expect("live snapshot");
        assert_eq!(rev1, 1);
        assert_eq!(store.context().observed_booleans.in_combat, Some(true));
        assert_eq!(store.context().observed_booleans.dialogue_open, None);
        assert_eq!(store.context().observed_booleans.observed_count(), 2);

        let absent = AdapterInternalSnapshot::absent_provider(
            "obs-absent-2",
            "wizard101",
            "uia-raw-view",
            Some(59852),
            Some(1_888_684_710),
            1_764_730_000_500,
        );
        let rev2 = store
            .ingest_adapter_snapshot(&absent)
            .expect("absent provider snapshot");
        assert_eq!(rev2, 2);
        assert!(store.context().observed_booleans.all_unknown());
        assert_eq!(store.context().zone, "Unknown");
        assert_eq!(store.context().position, None);
        assert_eq!(store.context().ui_node_count, 0);

        let snap = store.snapshot_filtered(DataTopicMask::from_topic(DataTopic::Context));
        let readback = snap
            .build_subscriber_readback("qual-sub-1")
            .expect("readback");
        assert_eq!(readback.identity, absent.identity);
        assert!(!readback.identity.provider_present);
        assert!(readback.observed_booleans.all_unknown());
    }

    #[test]
    fn absent_provider_claiming_observed_boolean_fails_closed() {
        let mut store = CategorizedDataStore::new();
        let mut bogus = AdapterInternalSnapshot::absent_provider(
            "obs-bogus-1",
            "wizard101",
            "uia-raw-view",
            Some(59852),
            Some(1_888_684_710),
            1_764_730_001_000,
        );
        bogus.booleans.in_combat = Some(false);
        let err = store
            .ingest_adapter_snapshot(&bogus)
            .expect_err("absent provider must reject observed booleans");
        assert!(err.contains("unknown (None)"));
        assert_eq!(store.sequence(), 0);
    }

    /// Codex's RUST-OCR-SUBSCRIBER-QUAL-01 reproducer: a resubmitted observation succeeded, and a
    /// distinct one a millisecond older replaced the current prompt with stale text.
    #[test]
    fn duplicate_and_stale_observations_change_nothing() {
        let at = |id: &str, provider: &str, hwnd: u64, ms: u64, prompt: &str| {
            let mut snap = AdapterInternalSnapshot::absent_provider(
                id,
                "wizard101",
                provider,
                Some(7),
                Some(hwnd),
                ms,
            );
            snap.identity.provider_present = true;
            snap.active_ui_prompt = Some(prompt.to_string());
            snap
        };
        let mut store = CategorizedDataStore::new();
        store
            .ingest_adapter_snapshot(&at("a", "ocr", 1, 1_000, "Open Harbor"))
            .expect("first");
        let before = store.clone();

        for rejected in [
            at("a", "ocr", 1, 1_000, "Open Harbor"),
            at("a", "ocr", 1, 2_000, "restamped retry"),
            at("b", "ocr", 1, 999, "older text"),
            at("c", "ui-tree", 1, 999, "older text from another provider"),
            at("d", "ui-tree", 1, 1_000, "same instant"),
        ] {
            assert!(store.ingest_adapter_snapshot(&rejected).is_err());
            assert_eq!(store, before);
        }

        // Another game window keeps its own ordering; the first still rejects its past.
        store
            .ingest_adapter_snapshot(&at("e", "ocr", 2, 500, "second window"))
            .expect("independent target");
        assert!(store
            .ingest_adapter_snapshot(&at("f", "ocr", 1, 999, "still old"))
            .is_err());
        store
            .ingest_adapter_snapshot(&at("g", "ocr", 1, 1_001, "newer"))
            .expect("newer");
        assert_eq!(store.context().active_ui_prompt.as_deref(), Some("newer"));

        for n in 0..(MAX_INGEST_TARGETS as u64 + 5) {
            store
                .ingest_adapter_snapshot(&at("h", "ocr", 100 + n, 10_000 + n, "x"))
                .expect("new target");
        }
        assert_eq!(store.ingest_watermarks.len(), MAX_INGEST_TARGETS);
    }

    #[test]
    fn live_and_replay_context_never_carry_into_each_other() {
        let mut store = CategorizedDataStore::new();
        let mut replayed = store.context().clone();
        replayed.replay_namespace = Some("replay::s1".to_string());
        replayed.recorded_observation_json = Some("{}".to_string());
        store.publish_context(replayed);

        let mut live = AdapterInternalSnapshot::absent_provider(
            "live-1",
            "wizard101",
            "ocr",
            Some(7),
            Some(1),
            1_000,
        );
        live.identity.provider_present = true;
        live.zone = Some("WizardCity/WC_Hub".to_string());
        store.ingest_adapter_snapshot(&live).expect("live");
        assert_eq!(store.context().replay_namespace, None);
        assert_eq!(store.context().recorded_observation_json, None);
    }

    #[test]
    fn readback_without_observation_identity_fails_closed() {
        let store = CategorizedDataStore::new();
        let snap = store.snapshot_filtered(DataTopicMask::from_topic(DataTopic::Context));
        let err = snap
            .build_subscriber_readback("qual-sub-1")
            .expect_err("snapshot without observation_identity must fail closed");
        assert!(err.contains("observation_identity"));
    }

    #[test]
    fn host_screen_sensors_never_stand_in_for_the_ui_tree_prompt() {
        let snapshot = |provider: &str, id: &str, ms: u64, nodes: usize| AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: id.to_string(),
                game_id: "w101".to_string(),
                provider_id: provider.to_string(),
                provider_present: true,
                target_pid: Some(1),
                target_hwnd: Some(2),
                captured_ms: ms,
            },
            zone: None,
            position: None,
            yaw_rad: None,
            booleans: ObservedContextBooleans::default(),
            active_ui_prompt: Some("Press X".to_string()),
            ui_node_count: nodes,
            ui_tree_nodes: Vec::new(),
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        };
        let mut store = CategorizedDataStore::new();
        store
            .ingest_provider_patch(&snapshot("rust-host-sensors:wgc-cached", "a", 1_000, 3))
            .expect("sensor");
        assert!(store.context().active_ui_prompt.is_some());
        assert!(store.ui_tree_prompt().is_none());
        // A provider with no UI tree is not a UI-tree view either.
        store
            .ingest_provider_patch(&snapshot("recorded-journal", "b", 1_010, 0))
            .expect("no tree");
        assert!(store.ui_tree_prompt().is_none());
        store
            .ingest_provider_patch(&snapshot("w101.ui_tree", "c", 1_020, 3))
            .expect("tree");
        // A later screen reading keeps the tree's own attribution.
        store
            .ingest_provider_patch(&snapshot("rust-host-sensors:wgc-cached", "d", 1_030, 0))
            .expect("sensor again");
        let (_, identity) = store.ui_tree_prompt().expect("tree prompt");
        assert_eq!(identity.observation_id, "c");
    }

    #[test]
    fn provider_slots_neither_outlive_a_full_snapshot_nor_stay_current_forever() {
        let observed = |id: &str, provider: &str, present: bool, ms: u64| {
            let mut snap = AdapterInternalSnapshot::absent_provider(
                id,
                "wizard101",
                provider,
                Some(1),
                Some(2),
                ms,
            );
            snap.identity.provider_present = present;
            snap
        };
        let pose = |id: &str, ms: u64| {
            let mut snap = observed(id, "memory", true, ms);
            snap.zone = Some("WizardCity/WC_Hub".to_string());
            snap
        };

        let mut store = CategorizedDataStore::new();
        store.ingest_provider_patch(&pose("a", 1000)).expect("pose");
        store
            .ingest_adapter_snapshot(&observed("b", "memory", false, 1100))
            .expect("full absent snapshot");
        store
            .ingest_provider_patch(&observed("c", "ocr", true, 1200))
            .expect("ocr");
        assert_eq!(store.context().zone, "Unknown");

        store.ingest_provider_patch(&pose("d", 2000)).expect("pose");
        let edge = 2000 + MAX_PROVIDER_SLOT_AGE_MS;
        store
            .ingest_provider_patch(&observed("e", "ocr", true, edge))
            .expect("ocr at the age limit");
        assert_eq!(store.context().zone, "WizardCity/WC_Hub");
        store
            .ingest_provider_patch(&observed("f", "ocr", true, edge + 1))
            .expect("ocr past the age limit");
        assert_eq!(store.context().zone, "Unknown");
    }

    #[test]
    fn omitted_yaw_is_none_while_observed_zero_yaw_is_some_zero() {
        let mut store = CategorizedDataStore::new();
        let mut omitted = AdapterInternalSnapshot::absent_provider(
            "yaw-omit-1",
            "wizard101",
            "ocr",
            Some(59852),
            Some(1),
            1000,
        );
        omitted.identity.provider_present = true;
        omitted.active_ui_prompt = Some("Press X".to_string());
        store.ingest_adapter_snapshot(&omitted).expect("omitted");
        assert_eq!(store.context().observed_yaw_rad, None);

        let mut explicit_zero = omitted.clone();
        explicit_zero.identity.observation_id = "yaw-zero-2".to_string();
        explicit_zero.identity.captured_ms = 2000;
        explicit_zero.yaw_rad = Some(0.0);
        store
            .ingest_adapter_snapshot(&explicit_zero)
            .expect("explicit zero");
        assert_eq!(store.context().observed_yaw_rad, Some(0.0));
    }

    #[test]
    fn observed_resource_vitals_clear_to_unknown_when_hud_disappears() {
        let mut store = CategorizedDataStore::new();
        assert!(store.resources().observed_vitals.all_unknown());

        store.publish_observed_vitals(Some(0.95), Some(0.80), None);
        assert_eq!(store.resources().observed_vitals.health_ratio, Some(0.95));
        assert_eq!(store.resources().observed_vitals.mana_ratio, Some(0.80));
        assert_eq!(store.resources().observed_vitals.energy_ratio, None);

        // HUD disappears -> explicit unknown vitals AND absent-provider snapshot clear observed_vitals.
        let absent = AdapterInternalSnapshot::absent_provider(
            "hud-gone-1",
            "wizard101",
            "rust-host-sensors:wgc-cached",
            Some(59852),
            Some(1),
            3000,
        );
        store.ingest_adapter_snapshot(&absent).expect("absent");
        assert!(store.resources().observed_vitals.all_unknown());
    }

    #[test]
    fn ingest_provider_patch_merges_sibling_providers_and_clears_only_lost_provider() {
        let mut store = CategorizedDataStore::new();

        // Provider 1 (pose/zone/combat) arrives first.
        let pose = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "pose-1".to_string(),
                game_id: "wizard101".to_string(),
                provider_id: "w101-memory".to_string(),
                provider_present: true,
                target_pid: Some(59852),
                target_hwnd: Some(10),
                captured_ms: 1000,
            },
            zone: Some("WizardCity/WC_Hub".to_string()),
            position: Some([1.0, 2.0, 3.0]),
            yaw_rad: Some(1.5),
            booleans: ObservedContextBooleans {
                in_combat: Some(false),
                grounded: Some(true),
                ..ObservedContextBooleans::default()
            },
            active_ui_prompt: None,
            ui_node_count: 0,
            ui_tree_nodes: Vec::new(),
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        };
        store.ingest_provider_patch(&pose).expect("pose patch");

        // Provider 2 (OCR prompt only) arrives next: must NOT clobber pose/zone/combat!
        let ocr = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "ocr-2".to_string(),
                game_id: "wizard101".to_string(),
                provider_id: "rust-host-sensors:wgc-cached".to_string(),
                provider_present: true,
                target_pid: Some(59852),
                target_hwnd: Some(10),
                captured_ms: 1050,
            },
            zone: None,
            position: None,
            yaw_rad: None,
            booleans: ObservedContextBooleans::default(),
            active_ui_prompt: Some("Open Harbor".to_string()),
            ui_node_count: 0,
            ui_tree_nodes: Vec::new(),
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        };
        store.ingest_provider_patch(&ocr).expect("ocr patch");

        assert_eq!(store.context().zone, "WizardCity/WC_Hub");
        assert_eq!(store.context().position, Some([1.0, 2.0, 3.0]));
        assert_eq!(store.context().observed_yaw_rad, Some(1.5));
        assert_eq!(store.context().observed_booleans.in_combat, Some(false));
        assert_eq!(
            store.context().active_ui_prompt.as_deref(),
            Some("Open Harbor")
        );

        // Losing OCR provider clears only prompt while preserving memory pose/zone.
        let ocr_lost = AdapterInternalSnapshot::absent_provider(
            "ocr-lost-3",
            "wizard101",
            "rust-host-sensors:wgc-cached",
            Some(59852),
            Some(10),
            1100,
        );
        store.ingest_provider_patch(&ocr_lost).expect("ocr lost");
        assert_eq!(store.context().active_ui_prompt, None);
        assert_eq!(store.context().zone, "WizardCity/WC_Hub");
        assert_eq!(store.context().observed_yaw_rad, Some(1.5));

        // Losing the remaining memory provider clears everything to unknown.
        let pose_lost = AdapterInternalSnapshot::absent_provider(
            "pose-lost-4",
            "wizard101",
            "w101-memory",
            Some(59852),
            Some(10),
            1150,
        );
        store.ingest_provider_patch(&pose_lost).expect("pose lost");
        assert_eq!(store.context().zone, "Unknown");
        assert_eq!(store.context().position, None);
        assert_eq!(store.context().observed_yaw_rad, None);
        assert!(store.context().observed_booleans.all_unknown());
    }

    #[test]
    fn slower_sibling_provider_within_freshness_window_merges_and_respects_barriers() {
        let mut store = CategorizedDataStore::new();

        // Fast provider (memory) lands first at t = 5000.
        let mut mem = AdapterInternalSnapshot::absent_provider(
            "mem-1",
            "wizard101",
            "w101-memory",
            Some(59852),
            Some(42),
            5_000,
        );
        mem.identity.provider_present = true;
        mem.zone = Some("WizardCity/WC_Hub".to_string());
        store.ingest_provider_patch(&mem).expect("mem patch");

        // Slower sibling provider (OCR) finishes later with a frame captured 120 ms earlier.
        let mut slow_ocr = AdapterInternalSnapshot::absent_provider(
            "ocr-1",
            "wizard101",
            "rust-host-sensors:wgc-cached",
            Some(59852),
            Some(42),
            4_880,
        );
        slow_ocr.identity.provider_present = true;
        slow_ocr.active_ui_prompt = Some("Press X to Talk".to_string());
        store
            .ingest_provider_patch(&slow_ocr)
            .expect("slower sibling within freshness window must be accepted");

        assert_eq!(store.context().zone, "WizardCity/WC_Hub");
        assert_eq!(
            store.context().active_ui_prompt.as_deref(),
            Some("Press X to Talk")
        );

        // Same provider going backwards against its own watermark is still rejected.
        let mut ocr_older = slow_ocr.clone();
        ocr_older.identity.observation_id = "ocr-old".to_string();
        ocr_older.identity.captured_ms = 4_850;
        assert!(store.ingest_provider_patch(&ocr_older).is_err());

        // Another sibling older than MAX_PROVIDER_SLOT_AGE_MS behind target watermark is rejected.
        let mut ancient = AdapterInternalSnapshot::absent_provider(
            "ancient-1",
            "wizard101",
            "late-provider",
            Some(59852),
            Some(42),
            5_000 - MAX_PROVIDER_SLOT_AGE_MS - 1,
        );
        ancient.identity.provider_present = true;
        assert!(store.ingest_provider_patch(&ancient).is_err());

        // Full snapshot at t = 5100 sets a barrier that older partial patches cannot cross.
        let full = AdapterInternalSnapshot::absent_provider(
            "full-barrier",
            "wizard101",
            "w101-memory",
            Some(59852),
            Some(42),
            5_100,
        );
        store.ingest_adapter_snapshot(&full).expect("full barrier");

        let mut pre_barrier = slow_ocr;
        pre_barrier.identity.observation_id = "ocr-pre-barrier".to_string();
        pre_barrier.identity.captured_ms = 5_050;
        assert!(store.ingest_provider_patch(&pre_barrier).is_err());
    }

    #[test]
    fn observed_vitals_carry_observation_identity_and_record_absent_clear() {
        let mut store = CategorizedDataStore::new();
        let id = ObservationIdentity {
            observation_id: "vitals-obs-1".to_string(),
            game_id: "wizard101".to_string(),
            provider_id: "rust-host-sensors:wgc-cached".to_string(),
            provider_present: true,
            target_pid: Some(59852),
            target_hwnd: Some(99),
            captured_ms: 9_000,
        };
        store.publish_observed_vitals_with_identity(Some(id.clone()), Some(0.82), Some(0.64), None);
        assert_eq!(store.resources().observation_identity.as_ref(), Some(&id));
        assert_eq!(store.resources().observed_vitals.health_ratio, Some(0.82));

        let absent = AdapterInternalSnapshot::absent_provider(
            "vitals-clear-2",
            "wizard101",
            "rust-host-sensors:wgc-cached",
            Some(59852),
            Some(99),
            9_500,
        );
        store.ingest_adapter_snapshot(&absent).expect("absent");
        assert!(store.resources().observed_vitals.all_unknown());
        assert_eq!(
            store.resources().observation_identity.as_ref(),
            Some(&absent.identity)
        );
    }

    #[test]
    fn tracked_quest_validation_and_atomic_provider_replacement_prevent_id_fabrication() {
        let mut store = CategorizedDataStore::new();

        // 1. Absent provider with tracked_quest must fail closed.
        let mut bad_absent = AdapterInternalSnapshot::absent_provider(
            "bad-absent-1",
            "w101",
            "recorded-journal",
            Some(42),
            Some(99),
            1_000,
        );
        bad_absent.tracked_quest = Some(ObservedQuestJournal {
            quest_id: Some("q-1".to_string()),
            observed_ms: 1_000,
            ..ObservedQuestJournal::default()
        });
        assert!(store.ingest_adapter_snapshot(&bad_absent).is_err());

        // 2. Future journal observed_ms (> identity.captured_ms) must fail closed.
        let future_journal = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "future-j-1".to_string(),
                game_id: "w101".to_string(),
                provider_id: "recorded-journal".to_string(),
                provider_present: true,
                target_pid: Some(42),
                target_hwnd: Some(99),
                captured_ms: 1_000,
            },
            tracked_quest: Some(ObservedQuestJournal {
                quest_id: Some("q-1".to_string()),
                observed_ms: 1_500,
                ..ObservedQuestJournal::default()
            }),
            ..AdapterInternalSnapshot::default()
        };
        assert!(store.ingest_provider_patch(&future_journal).is_err());

        // 3. Recorded journal producer publishes stable quest_id + stage_id + observed_ms.
        let journal = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "journal-1".to_string(),
                game_id: "w101".to_string(),
                provider_id: "recorded-journal".to_string(),
                provider_present: true,
                target_pid: Some(42),
                target_hwnd: Some(99),
                captured_ms: 2_000,
            },
            booleans: ObservedContextBooleans {
                loading: Some(false),
                in_combat: Some(false),
                ..ObservedContextBooleans::default()
            },
            tracked_quest: Some(ObservedQuestJournal {
                quest_id: Some("quest-A".to_string()),
                stage_id: Some("stage-x".to_string()),
                quest_title: Some("The Great Search".to_string()),
                objective_text: Some("Talk To Merle Ambrose in The Commons".to_string()),
                observed_ms: 2_000,
                quest_completed: Some(false),
                source: Some("recorded-journal".to_string()),
            }),
            ..AdapterInternalSnapshot::default()
        };
        store.ingest_provider_patch(&journal).expect("journal");

        // 4. Sibling pose provider (tracked_quest: None) preserves recorded journal intact.
        let pose = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "pose-2".to_string(),
                game_id: "w101".to_string(),
                provider_id: "w101-pose".to_string(),
                provider_present: true,
                target_pid: Some(42),
                target_hwnd: Some(99),
                captured_ms: 2_100,
            },
            zone: Some("WizardCity/WC_Hub".to_string()),
            ..AdapterInternalSnapshot::default()
        };
        store.ingest_provider_patch(&pose).expect("pose");
        let after_pose = store
            .context()
            .tracked_quest
            .as_ref()
            .expect("journal preserved");
        assert_eq!(after_pose.quest_id.as_deref(), Some("quest-A"));
        assert_eq!(after_pose.stage_id.as_deref(), Some("stage-x"));

        // 5. Newer OCR-only provider replaces tracked_quest atomically WITHOUT inheriting
        //    older provider's quest_id/stage_id.
        let ocr = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "ocr-3".to_string(),
                game_id: "w101".to_string(),
                provider_id: "rust-host-sensors:ocr".to_string(),
                provider_present: true,
                target_pid: Some(42),
                target_hwnd: Some(99),
                captured_ms: 2_200,
            },
            tracked_quest: Some(ObservedQuestJournal {
                quest_id: None,
                stage_id: None,
                quest_title: None,
                objective_text: Some("Go To Unicorn Way".to_string()),
                observed_ms: 2_200,
                quest_completed: None,
                source: Some("sensor:ocr".to_string()),
            }),
            ..AdapterInternalSnapshot::default()
        };
        store.ingest_provider_patch(&ocr).expect("ocr");
        let after_ocr = store
            .context()
            .tracked_quest
            .as_ref()
            .expect("ocr quest present");
        assert_eq!(after_ocr.quest_id, None);
        assert_eq!(after_ocr.stage_id, None);
        assert_eq!(
            after_ocr.objective_text.as_deref(),
            Some("Go To Unicorn Way")
        );
    }

    #[test]
    fn cross_provider_journal_selects_by_observed_ms_with_deterministic_ties_and_never_regresses() {
        let make_patch = |obs_id: &str,
                          provider: &str,
                          captured_ms: u64,
                          observed_ms: u64,
                          stage: &str,
                          source: &str| {
            AdapterInternalSnapshot {
                identity: ObservationIdentity {
                    observation_id: obs_id.to_string(),
                    game_id: "w101".to_string(),
                    provider_id: provider.to_string(),
                    provider_present: true,
                    target_pid: Some(4242),
                    target_hwnd: Some(9999),
                    captured_ms,
                },
                tracked_quest: Some(ObservedQuestJournal {
                    quest_id: Some("quest-rosa".to_string()),
                    stage_id: Some(stage.to_string()),
                    quest_title: Some("Red Rosa".to_string()),
                    objective_text: Some("Talk To Red Rosa in Walruskberg Harbor".to_string()),
                    observed_ms,
                    quest_completed: Some(false),
                    source: Some(source.to_string()),
                }),
                ..AdapterInternalSnapshot::default()
            }
        };

        // 1. Exact Codex clock-divergence repro: fresh 1795762289936 must NOT regress to cached
        //    1795762287941 wrapped in newer envelopes, and must advance on 1795762289938 & 1795762289940.
        let mut store = CategorizedDataStore::new();
        store
            .ingest_provider_patch(&make_patch(
                "rosa-1",
                "recorded-ui-tree",
                1_795_762_289_936,
                1_795_762_289_936,
                "stage-1",
                "recorded-ui-tree",
            ))
            .expect("initial fresh");
        assert_eq!(
            store
                .context()
                .tracked_quest
                .as_ref()
                .map(|q| q.observed_ms),
            Some(1_795_762_289_936)
        );

        // Two peers deliver stale cached 1795762287941 in NEWER envelopes (950 and 955).
        store
            .ingest_provider_patch(&make_patch(
                "peer-a-stale",
                "peer-cache-a",
                1_795_762_289_950,
                1_795_762_287_941,
                "stage-0-stale",
                "peer-cache-a",
            ))
            .expect("peer a");
        store
            .ingest_provider_patch(&make_patch(
                "peer-b-stale",
                "peer-cache-b",
                1_795_762_289_955,
                1_795_762_287_941,
                "stage-0-stale",
                "peer-cache-b",
            ))
            .expect("peer b");
        let after_stale = store.context().tracked_quest.as_ref().expect("journal");
        assert_eq!(after_stale.observed_ms, 1_795_762_289_936);
        assert_eq!(after_stale.source.as_deref(), Some("recorded-ui-tree"));
        assert_eq!(after_stale.stage_id.as_deref(), Some("stage-1"));

        // Fresh observations 938 and 940 advance immediately even though peer-cache-b's envelope (955) is newer.
        store
            .ingest_provider_patch(&make_patch(
                "rosa-2",
                "recorded-ui-tree",
                1_795_762_289_938,
                1_795_762_289_938,
                "stage-1",
                "recorded-ui-tree",
            ))
            .expect("rosa 938");
        assert_eq!(
            store
                .context()
                .tracked_quest
                .as_ref()
                .map(|q| q.observed_ms),
            Some(1_795_762_289_938)
        );
        store
            .ingest_provider_patch(&make_patch(
                "rosa-3",
                "recorded-ui-tree",
                1_795_762_289_940,
                1_795_762_289_940,
                "stage-2",
                "recorded-ui-tree",
            ))
            .expect("rosa 940");
        let after_fresh = store.context().tracked_quest.as_ref().expect("fresh");
        assert_eq!(after_fresh.observed_ms, 1_795_762_289_940);
        assert_eq!(after_fresh.stage_id.as_deref(), Some("stage-2"));
        assert_eq!(after_fresh.source.as_deref(), Some("recorded-ui-tree"));

        // 2. Deterministic tie-breaking on equal observed_ms regardless of arrival order.
        let p_alpha = make_patch("t-a", "peer-alpha", 5_000, 5_000, "stage-alpha", "alpha");
        let p_beta = make_patch("t-b", "peer-beta", 5_000, 5_000, "stage-beta", "beta");

        let mut s_ab = CategorizedDataStore::new();
        s_ab.ingest_provider_patch(&p_alpha).expect("a");
        s_ab.ingest_provider_patch(&p_beta).expect("b");

        let mut s_ba = CategorizedDataStore::new();
        s_ba.ingest_provider_patch(&p_beta).expect("b");
        s_ba.ingest_provider_patch(&p_alpha).expect("a");

        assert_eq!(s_ab.context().tracked_quest, s_ba.context().tracked_quest);
        assert_eq!(
            s_ab.context()
                .tracked_quest
                .as_ref()
                .and_then(|q| q.source.as_deref()),
            Some("beta")
        );
    }

    #[test]
    fn journal_clock_floor_is_scoped_per_target_across_target_switches_and_full_snapshots() {
        let make_snap = |obs_id: &str,
                         pid: u32,
                         hwnd: u64,
                         provider: &str,
                         captured_ms: u64,
                         observed_ms: u64,
                         stage: &str,
                         vitals: Option<ObservedResourceVitals>| {
            AdapterInternalSnapshot {
                identity: ObservationIdentity {
                    observation_id: obs_id.to_string(),
                    game_id: "w101".to_string(),
                    provider_id: provider.to_string(),
                    provider_present: true,
                    target_pid: Some(pid),
                    target_hwnd: Some(hwnd),
                    captured_ms,
                },
                tracked_quest: Some(ObservedQuestJournal {
                    quest_id: Some("quest-A".to_string()),
                    stage_id: Some(stage.to_string()),
                    quest_title: Some("Red Rosa".to_string()),
                    objective_text: Some("Talk To Red Rosa in Walruskberg Harbor".to_string()),
                    observed_ms,
                    quest_completed: Some(false),
                    source: Some(provider.to_string()),
                }),
                observed_vitals: vitals,
                ..AdapterInternalSnapshot::default()
            }
        };

        let mut store = CategorizedDataStore::new();

        // 1. Target A establishes journal clock floor = 5_000 and vitals (0.95, 0.85).
        store
            .ingest_provider_patch(&make_snap(
                "a-1",
                100,
                1000,
                "prov-a",
                5_000,
                5_000,
                "stage-a1",
                Some(ObservedResourceVitals {
                    health_ratio: Some(0.95),
                    mana_ratio: Some(0.85),
                    energy_ratio: None,
                }),
            ))
            .expect("target A initial");
        assert_eq!(
            store
                .context()
                .tracked_quest
                .as_ref()
                .and_then(|q| q.stage_id.as_deref()),
            Some("stage-a1")
        );
        assert_eq!(store.resources().observed_vitals.health_ratio, Some(0.95));

        // 2. Target switch to Target B (different pid/hwnd) with an EARLIER clock (1_000):
        //    Target A's floor (5_000) MUST NOT block Target B's fresh timeline.
        store
            .ingest_provider_patch(&make_snap(
                "b-1", 200, 2000, "prov-b", 1_000, 1_000, "stage-b1", None,
            ))
            .expect("target B initial");
        let b_q = store
            .context()
            .tracked_quest
            .as_ref()
            .expect("target B quest");
        assert_eq!(b_q.stage_id.as_deref(), Some("stage-b1"));
        assert_eq!(b_q.observed_ms, 1_000);

        // 3. Target A receives a STALE cached journal (4_000 < 5_000) via full snapshot AFTER
        //    Target B became active: must NOT resurrect stage-a0-stale (fails closed to None).
        store
            .ingest_adapter_snapshot(&make_snap(
                "a-2-stale-full",
                100,
                1000,
                "prov-a-cache",
                6_000,
                4_000,
                "stage-a0-stale",
                None,
            ))
            .expect("target A full snapshot accepted envelope");
        assert_eq!(
            store.context().tracked_quest,
            None,
            "stale Target A journal below floor 5_000 must fail closed after target switch"
        );

        // 4. Target A receives a FRESH journal (5_010 >= 5_000) and advances cleanly.
        store
            .ingest_provider_patch(&make_snap(
                "a-3-fresh",
                100,
                1000,
                "prov-a",
                6_100,
                5_010,
                "stage-a2",
                None,
            ))
            .expect("target A fresh");
        let a_q = store
            .context()
            .tracked_quest
            .as_ref()
            .expect("target A fresh quest");
        assert_eq!(a_q.stage_id.as_deref(), Some("stage-a2"));
        assert_eq!(a_q.observed_ms, 5_010);

        // 5. Target B rejects stale cached journal below Target B's own floor (900 < 1_000),
        //    retaining Target B's active stage-b1 (1_000).
        store
            .ingest_provider_patch(&make_snap(
                "b-2-stale",
                200,
                2000,
                "prov-b-cache",
                1_200,
                900,
                "stage-b0-stale",
                None,
            ))
            .expect("target B stale patch envelope");
        let b_after_stale = store
            .context()
            .tracked_quest
            .as_ref()
            .expect("target B retains stage-b1");
        assert_eq!(b_after_stale.stage_id.as_deref(), Some("stage-b1"));
        assert_eq!(b_after_stale.observed_ms, 1_000);

        // 6. Invalid observed_vitals (absent provider or out-of-range) fail closed.
        let mut bad_absent = AdapterInternalSnapshot::absent_provider(
            "bad-abs-v",
            "w101",
            "prov-a",
            Some(100),
            Some(1000),
            6_200,
        );
        bad_absent.observed_vitals = Some(ObservedResourceVitals {
            health_ratio: Some(0.5),
            mana_ratio: None,
            energy_ratio: None,
        });
        assert!(store.ingest_adapter_snapshot(&bad_absent).is_err());

        let bad_range = make_snap(
            "bad-range-v",
            100,
            1000,
            "prov-a",
            6_300,
            5_020,
            "stage-a3",
            Some(ObservedResourceVitals {
                health_ratio: Some(1.5),
                mana_ratio: Some(0.5),
                energy_ratio: None,
            }),
        );
        assert!(store.ingest_provider_patch(&bad_range).is_err());
    }
}
