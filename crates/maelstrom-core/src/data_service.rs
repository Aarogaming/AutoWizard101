//! `data_service`: Typed 6-domain categorized data store and topic-filtered pub/sub contracts.
//!
//! Organizes Maelstrom's runtime truth into six explicit domains:
//! 1. `Context`: Ephemeral spatial/scene observations (zone, pose, combat/dialogue/UI prompts).
//! 2. `Knowledge`: Static & distilled game packs (`WorldTopologyPack`, `CombatKnowledgePack`, cards).
//! 3. `Intent`: Active quest objective, progression stage, maintenance detours, dungeon floor state.
//! 4. `Resources`: Wizard vitals, energy, gold, backpack, stats, milestones, teleport/sigil timers.
//! 5. `Actions`: Registered capabilities, active operation/input lease, latches, and last receipt.
//! 6. `Governance`: Operating mode, dispatch gate state, recovery phase, and backend safety policy.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Deserializer, Serialize};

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

/// Domain 4 (`Resources`): Character vitals, energy, currency, bag capacity, stats, and cooldowns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourcesDomainState {
    pub revision: u64,
    pub wizard_school: String,
    pub wizard_level: u32,
    pub health_ratio: f64,
    pub mana_ratio: f64,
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
}

impl CategorizedDataStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn publish_context(&mut self, mut next: ContextDomainState) -> u64 {
        self.sequence = self.sequence.saturating_add(1);
        next.revision = self.context.revision.saturating_add(1).max(next.revision);
        let rev = next.revision;
        self.context = next;
        rev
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
        let mut next_ctx = self.context.clone();
        next_ctx.observed_ms = obs.clock.virtual_time_ms as f64;
        next_ctx.in_combat = obs.in_combat.unwrap_or(false);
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

    pub fn publish_actions(&mut self, mut next: ActionsDomainState) -> u64 {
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
