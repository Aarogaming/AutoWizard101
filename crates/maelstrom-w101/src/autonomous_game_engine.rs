//! `autonomous_game_engine`: Top-level autonomous executive and mode multiplexer.
//!
//! Orchestrates the complete Maelstrom autonomous game loop by multiplexing between:
//! 1. `NavigationSessionOrchestrator`: Pathfinding, waypoint tracking, dynamic mob evasion,
//!    and geometry unstuck recovery.
//! 2. `CombatSessionOrchestrator`: Tactical card turn evaluation, card-drag actuation streaming,
//!    single-use round commitment, and emergency low-health flee gating.
//! 3. `DispatchSupervisor`: Hostile pause triggers (loading screens, window focus loss, human activity),
//!    sustained quiet verification, and fail-safe key release latches.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.autonomy.mode-multiplex",
        inputs: &[
            "visual-reflex",
            "pose",
            "hazards",
            "pips",
            "hand",
            "combatants",
            "focus",
            "human-activity",
            "supervisor",
        ],
        outputs: &["input-events"],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Resources,
            DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[
        "w101.combat.turn-execution",
        "w101.fishing.session",
        "w101.minigame.silver-chest",
        "w101.economy.craft-and-trade",
        "w101.gardening.session",
        "w101.housing.planting",
        "w101.housing.castle-magic",
    ],
};

use crate::castle_housing_and_plot_engine::{PlantingStep, PlantingStepRequest};
use crate::castle_magic_and_estate_orchestrator::{CastleMagicStep, CastleMagicStepRequest};

use crate::bazaar_and_crafting_orchestrator::{CraftStep, CraftStepRequest};
use crate::combat_session_orchestrator::{TurnExecute, TurnExecutionRequest};
use crate::fishing_session_orchestrator::{FishingStep, FishingStepRequest};
use crate::gardening_session_orchestrator::{GardenStep, GardenStepRequest};
use crate::silver_chest_orchestrator::{SilverChestStep, SilverChestStepRequest};
use maelstrom_core::data_service::{CallError, MasterRegistry};

use maelstrom_core::costmap::Vec2D;
use maelstrom_core::dispatch_supervisor::{
    DispatchState, DispatchSupervisor, OperatingMode, PauseTrigger,
};
use maelstrom_core::normalized_interaction::NormalizedInteractionScaler;
use maelstrom_core::safety_veto::SafetyVetoFilter;
use maelstrom_core::steering::Pose2D;
use maelstrom_core::InputEvent;

pub use crate::bazaar_and_crafting_orchestrator::{
    starter_novice_dagger, starter_novice_ring, transmute_black_pearl, transmute_diamond,
    BazaarAndCraftingConfig, BazaarAndCraftingOrchestrator, BazaarAndCraftingPhase,
    BazaarCraftingStats, BazaarCraftingStepReceipt, BazaarPolicy, BazaarTransaction, CrafterRank,
    CraftingRecipe, CraftingSlot, CraftingStationKind, CraftingSynthesisDecision, RecipeIngredient,
};
pub use crate::castle_housing_and_plot_engine::{
    seed_couch_potatoes, seed_evil_magma_peas, seed_king_parsley, CastleHousingAndPlotEngine,
    CastleHousingConfig, CastleHousingStats, GardenPlot, HousingActionProposal, HousingCategory,
    HousingItem, HousingSessionPhase, HousingStepReceipt, PlotSize, SeedSpecification,
};
pub use crate::castle_magic_and_estate_orchestrator::{
    CastleMagicAndEstateOrchestrator, CastleMagicConfig, CastleMagicPhase, CastleMagicStats,
    CastleMagicStepReceipt, EstateZone, MagicActionKind, MagicItemEntity, MagicTriggerType,
    TapestryTeleport,
};
pub use crate::combat_session_orchestrator::{
    CombatOrchestratorConfig, CombatSessionOrchestrator, CombatSessionPhase, RoundActionReceipt,
};
pub use crate::combat_turn_evaluator::{
    CombatCardCandidate, CombatDecision, CombatPips, CombatTurnEvaluator, CombatantState,
};
pub use crate::deck_profile_manager::{
    starter_boss_feint_profile, starter_mob_aoe_profile, starter_school_prism_profile,
    DeckCardEntry, DeckProfile, DeckProfileConfig, DeckProfileManager, DeckSwapDecision,
};
pub use crate::domain_subsystem::{
    DomainSubsystem, PerceptionContext, SubsystemRegistry, SubsystemTelemetry,
};
pub use crate::fishing_domain::FishingSessionStats;
pub use crate::fishing_session_orchestrator::{
    FishingOrchestratorConfig, FishingOrchestratorStep, FishingSessionOrchestrator,
    FishingSessionPhase,
};
pub use crate::gardening_session_orchestrator::{
    GardenPlant, GardeningActionProposal, GardeningConfig, GardeningPolicy,
    GardeningSessionOrchestrator, GardeningSessionPhase, GardeningSpell, GardeningStats,
    GardeningStepReceipt, PestRank, PlantGrowthStage, PlantNeed,
};
use crate::ladder_interlock_engine::{
    InterlockDecision, LadderInterlockEngine, W101TagTelemetryExt,
};
pub use crate::minigame_domain::SilverChestPuzzleType;
use crate::navigation_session_orchestrator::{
    MobHazard, NavigationOrchestratorConfig, NavigationSessionOrchestrator,
};
pub use crate::pet_and_cantrip_arbiter::{
    CantripArbiterConfig, CantripCategory, CantripDispatchDecision, CantripEnergyPool,
    CantripSpell, PetAndCantripArbiter, PetCombatState, PetWillCastDecision, PetWillCastTalent,
};
pub use crate::pet_pavilion_orchestrator::{
    DanceArrow, PetPavilionConfig, PetPavilionOrchestrator, PetSnack, PetStatType,
    PetTrainingOrchestratorStep, PetTrainingPhase, PetTrainingStepReceipt, SnackAffinity,
    SnackFeedingPolicy,
};
use crate::quest_domain::ZONE_HEADMASTER_OFFICE;
pub use crate::quest_interpreter::{DialogueState, DialogueStateMachine, W101QuestFact};
pub use crate::quest_objective_executor::{
    MobEngagementPolicy, ObjectiveStatus, QuestObjectiveExecutor,
};
pub use crate::quest_route_synthesizer::{
    enrollment_chain, good_impression_chain, lore_of_magic_chain, unicorn_way_chain, QuestChain,
    QuestRoute, QuestRouteSynthesizer,
};
pub use crate::reagent_and_loot_collector::{
    classify_reagent, parse_interact_prompt, PurchaseGuardDecision, ReagentAndLootCollector,
    ReagentCollectorConfig, ReagentCollectorStats, ReagentRarity, WorldInteractKind,
};
pub use crate::silver_chest_orchestrator::{
    ShockALockState, ShockALockTile, ShockALockTileType, SilverChestConfig,
    SilverChestOrchestrator, SilverChestPhase, SilverChestStepReceipt,
};
use crate::spellbook_controller_schema::SpellbookFolio;
pub use crate::teleport_gatekeeper::{
    MarkedLocation, TeleportConfig, TeleportDecision, TeleportGatekeeper, TeleportRejectionReason,
    TeleportType,
};
pub use crate::treasure_card_quiver::{
    DiscardSelector, SideboardQuiver, TcCategory, TcDemandReason, TcDrawDemand, TcDrawEvaluator,
    TcDrawPlan, TcDrawPolicyConfig, TreasureCard,
};
pub use crate::vitals_recovery_manager::{
    RecoveryCycleAction, RecoveryState, VitalsRecoveryConfig, VitalsRecoveryManager,
};
pub use maelstrom_core::goap::DeckProfileTag;

/// High-level executive operational state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineState {
    /// Initializing session; waiting for first valid observation frame.
    Initializing,
    /// Actively traversing the world along quest waypoints.
    FreeRoamNavigation,
    /// Engaged in turn-based combat within a duel circle.
    TurnBasedCombat,
    /// Interacting with an NPC, reading dialogue, or accepting quest rewards.
    NpcDialogueInteraction,
    /// Engaged in acoustic fishing at a pond or water basin.
    AcousticFishing,
    /// Engaged in Pet Pavilion mini-game training and authorized snack feeding.
    PetPavilionTraining,
    /// Engaged in solving a World Silver Chest puzzle lock (ShockALock, CatchAKey, etc.).
    SilverChestPuzzle,
    /// Engaged in Bazaar trading or Crafting Station item synthesis.
    BazaarAndCrafting,
    /// Engaged in autonomous gardening plot maintenance, need satisfaction, and crop harvesting.
    GardeningMaintenance,
    /// Engaged in castle housing item placement, 69-plot bed synthesis, and seed planting.
    CastleHousingPlot,
    /// Engaged in Castle Magic scripting, triggers, tapestries, and estate transitions.
    CastleMagicEstate,
    /// Suspended due to loading screen, window focus loss, or human mouse activity.
    SupervisorPaused,
    /// Health or mana is critically depleted; navigation gated to demand recovery.
    VitalRecoveryGated,
    /// Destination reached with all active waypoints satisfied.
    SessionCompleted,
    /// Terminal stop commanded or unrecoverable state.
    Terminated,
}

/// Compact 64-byte stack-allocated text buffer implementing `Copy` for zero-allocation prompt transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptTextBuffer {
    pub bytes: [u8; 64],
    pub len: u8,
}

impl Default for PromptTextBuffer {
    fn default() -> Self {
        Self::empty()
    }
}

impl Serialize for PromptTextBuffer {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PromptTextBuffer {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PromptVisitor;
        impl<'de> serde::de::Visitor<'de> for PromptVisitor {
            type Value = PromptTextBuffer;
            fn expecting(&self, formatter: &mut core::fmt::Formatter) -> core::fmt::Result {
                formatter.write_str("a prompt string up to 64 bytes")
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(PromptTextBuffer::from_str(v))
            }
        }
        deserializer.deserialize_str(PromptVisitor)
    }
}

impl PromptTextBuffer {
    pub const fn empty() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }

    pub fn from_str(s: &str) -> Self {
        let mut buf = [0u8; 64];
        let bytes = s.as_bytes();
        let len = bytes.len().min(64);
        let mut i = 0;
        while i < len {
            buf[i] = bytes[i];
            i += 1;
        }
        Self {
            bytes: buf,
            len: len as u8,
        }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

/// Unified sensory observations ingested by the engine on each tick.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct VisualReflexInput {
    pub in_combat: bool,
    pub is_loading: bool,
    pub is_quiet: bool,
    pub health_ratio: Option<f64>,
    pub mana_ratio: Option<f64>,
    pub interact_prompt: bool,
    pub in_dialogue: bool,
    pub prompt_text: Option<PromptTextBuffer>,
}

impl VisualReflexInput {
    pub const fn new(
        in_combat: bool,
        is_loading: bool,
        is_quiet: bool,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
    ) -> Self {
        Self {
            in_combat,
            is_loading,
            is_quiet,
            health_ratio,
            mana_ratio,
            interact_prompt: false,
            in_dialogue: false,
            prompt_text: None,
        }
    }

    pub const fn with_dialogue(mut self, interact_prompt: bool, in_dialogue: bool) -> Self {
        self.interact_prompt = interact_prompt;
        self.in_dialogue = in_dialogue;
        self
    }

    pub fn with_prompt_text(mut self, text: &str) -> Self {
        self.prompt_text = Some(PromptTextBuffer::from_str(text));
        self.interact_prompt = true;
        self
    }
}

/// Configuration settings for the autonomous game engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutonomousEngineConfig {
    pub combat_config: CombatOrchestratorConfig,
    pub navigation_config: NavigationOrchestratorConfig,
    pub vitals_config: VitalsRecoveryConfig,
    pub teleport_config: TeleportConfig,
    pub deck_profile_config: DeckProfileConfig,
    pub tc_policy_config: TcDrawPolicyConfig,
    pub cantrip_config: CantripArbiterConfig,
    pub fishing_config: FishingOrchestratorConfig,
    pub pet_pavilion_config: PetPavilionConfig,
    pub silver_chest_config: SilverChestConfig,
    pub reagent_config: ReagentCollectorConfig,
    pub bazaar_crafting_config: BazaarAndCraftingConfig,
    pub gardening_config: GardeningConfig,
    pub housing_config: CastleHousingConfig,
    pub castle_magic_config: CastleMagicConfig,
    /// Minimum health ratio below which free-roam navigation is blocked (pack
    /// `vitals_policy.min_safe_health_ratio`).
    pub min_safe_health_ratio: f64,
    /// Minimum mana ratio below which free-roam navigation is blocked (pack
    /// `vitals_policy.min_safe_secondary_ratio`).
    pub min_safe_mana_ratio: f64,
}

/// One vitals floor from the W101 pack (`games/w101/vitals_policy.json`). If the embedded file
/// ever fails to parse it is 1.0, so free roam holds for recovery unless vitals are full.
fn pack_vitals_floor(key: &str) -> f64 {
    maelstrom_core::policy_tables::PackPolicy::parse(
        crate::vitals_recovery_manager::PACK_VITALS_POLICY,
        "/vitals_policy",
    )
    .and_then(|p| p.number(key))
    .unwrap_or(1.0)
}

impl Default for AutonomousEngineConfig {
    fn default() -> Self {
        Self {
            combat_config: CombatOrchestratorConfig::default(),
            navigation_config: NavigationOrchestratorConfig::default(),
            vitals_config: VitalsRecoveryConfig::default(),
            teleport_config: TeleportConfig::default(),
            deck_profile_config: DeckProfileConfig::default(),
            tc_policy_config: TcDrawPolicyConfig::default(),
            cantrip_config: CantripArbiterConfig::default(),
            fishing_config: FishingOrchestratorConfig::default(),
            pet_pavilion_config: PetPavilionConfig::default(),
            silver_chest_config: SilverChestConfig::default(),
            reagent_config: ReagentCollectorConfig::default(),
            bazaar_crafting_config: BazaarAndCraftingConfig::default(),
            gardening_config: GardeningConfig::default(),
            housing_config: CastleHousingConfig::default(),
            castle_magic_config: CastleMagicConfig::default(),
            min_safe_health_ratio: pack_vitals_floor("min_safe_health_ratio"),
            min_safe_mana_ratio: pack_vitals_floor("min_safe_secondary_ratio"),
        }
    }
}

/// Product of an autonomous engine execution cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineCycleOutput {
    pub state: EngineState,
    pub supervisor_state: DispatchState,
    pub events: Vec<InputEvent>,
    pub in_combat: bool,
    pub is_loading: bool,
    pub health_ratio: Option<f64>,
    pub mana_ratio: Option<f64>,
    /// How long health or mana has been unreadable on a focused, loaded client; `None` while both
    /// are read. A value that keeps growing means the readers are broken, not that a frame blinked.
    pub vitals_unreadable_ms: Option<f64>,
    /// This cycle withheld a combat turn or a possibly fight-starting interact press because
    /// health or mana was unread.
    pub engagement_held: bool,
    /// Health or mana was unread this cycle but deduced from a recent reading, so an ongoing
    /// duel could still be planned. `health_ratio` and `mana_ratio` stay as observed.
    pub vitals_estimated: bool,
    pub combat_round: u32,
    pub current_waypoint_index: usize,
    pub is_arrived: bool,
    pub interlock_decision: Option<InterlockDecision>,
    pub combat_phase: Option<CombatSessionPhase>,
    pub combat_decision: Option<CombatDecision>,
    pub combat_action_submitted: bool,
    pub dialogue_state: Option<DialogueState>,
    pub objective_progress: Option<(u32, u32)>,
    pub objective_satisfied: bool,
    pub available_potions: u32,
    pub is_vitals_recovering: bool,
    pub teleport_action: Option<TeleportType>,
    pub active_mark_zone: Option<String>,
    pub active_deck_profile: DeckProfileTag,
    pub sideboard_tc_count: usize,
    pub tc_demand: Option<TcCategory>,
    pub pet_decision: Option<PetWillCastDecision>,
    pub cantrip_decision: Option<CantripDispatchDecision>,
    pub fishing_phase: Option<FishingSessionPhase>,
    pub fishing_step: Option<FishingOrchestratorStep>,
    pub pet_training_phase: Option<PetTrainingPhase>,
    pub pet_training_step: Option<PetTrainingOrchestratorStep>,
    pub silver_chest_phase: Option<SilverChestPhase>,
    pub silver_chest_step: Option<SilverChestStepReceipt>,
    pub bazaar_crafting_phase: Option<BazaarAndCraftingPhase>,
    pub bazaar_crafting_step: Option<BazaarCraftingStepReceipt>,
    pub gardening_phase: Option<GardeningSessionPhase>,
    pub gardening_step: Option<GardeningStepReceipt>,
    pub housing_phase: Option<HousingSessionPhase>,
    pub housing_step: Option<HousingStepReceipt>,
    pub castle_magic_phase: Option<CastleMagicPhase>,
    pub castle_magic_step: Option<CastleMagicStepReceipt>,
    pub world_interact: Option<WorldInteractKind>,
    pub crown_purchase_blocked: bool,
}

/// Top-level autonomous executive and mode multiplexer.
#[derive(Debug)]
pub struct AutonomousGameEngine {
    config: AutonomousEngineConfig,
    state: EngineState,
    supervisor: DispatchSupervisor,
    combat_orchestrator: CombatSessionOrchestrator,
    nav_orchestrator: NavigationSessionOrchestrator,
    dialogue_sm: DialogueStateMachine,
    current_zone: String,
    route_synthesizer: QuestRouteSynthesizer,
    active_quest: Option<W101QuestFact>,
    active_chain: Option<QuestChain>,
    active_route: Option<QuestRoute>,
    objective_executor: Option<QuestObjectiveExecutor>,
    vitals_recovery: VitalsRecoveryManager,
    teleport_gatekeeper: TeleportGatekeeper,
    deck_manager: DeckProfileManager,
    quiver: SideboardQuiver,
    pet_arbiter: PetAndCantripArbiter,
    fishing_orchestrator: FishingSessionOrchestrator,
    pet_pavilion_orchestrator: PetPavilionOrchestrator,
    silver_chest_orchestrator: SilverChestOrchestrator,
    reagent_collector: ReagentAndLootCollector,
    bazaar_crafting_orchestrator: BazaarAndCraftingOrchestrator,
    active_crafting_recipe: Option<CraftingRecipe>,
    active_crafting_station: Option<CraftingStationKind>,
    gardening_orchestrator: GardeningSessionOrchestrator,
    housing_engine: CastleHousingAndPlotEngine,
    active_seed_spec: Option<SeedSpecification>,
    castle_magic_orchestrator: CastleMagicAndEstateOrchestrator,
    safety_veto: SafetyVetoFilter,
    subsystem_registry: SubsystemRegistry,
    interlock_engine: Option<LadderInterlockEngine>,
    active_folio: Option<SpellbookFolio>,
    last_step_time_ms: f64,
    cycle_counter: u64,
    encounters_completed: u32,
    was_in_combat: bool,
    /// Host time at which health or mana was first unread in the current unbroken stretch.
    vitals_unread_since_ms: Option<f64>,
    /// Last health reading and its host time, kept only while nothing could have changed it unseen.
    last_health: Option<(f64, f64)>,
    /// Last mana reading and its host time, under the same rule.
    last_mana: Option<(f64, f64)>,
    /// Registry the engine's combat, fishing, chest, crafting and gardening calls go through.
    capabilities: MasterRegistry,
    refused_call: Option<CallError>,
}

/// How long a reading may stand in for a gauge that stops resolving. The owner's rule
/// (2026-12-03) names a full reading three seconds old as still usable; the margin covers one
/// missed capture beyond that.
pub const VITALS_CARRY_MS: f64 = 5_000.0;

impl AutonomousGameEngine {
    /// Creates a new `AutonomousGameEngine`.
    pub fn new(
        config: AutonomousEngineConfig,
        evaluator: CombatTurnEvaluator,
        scaler: NormalizedInteractionScaler,
        operating_mode: OperatingMode,
        seed: u64,
    ) -> Self {
        let player_school = evaluator.player_school;
        let combat_orchestrator =
            CombatSessionOrchestrator::new(config.combat_config.clone(), evaluator, scaler, seed);
        let nav_orchestrator = NavigationSessionOrchestrator::new(config.navigation_config.clone());
        let supervisor = DispatchSupervisor::new(operating_mode);
        let vitals_recovery = VitalsRecoveryManager::new(config.vitals_config.clone());
        let teleport_gatekeeper = TeleportGatekeeper::new(config.teleport_config.clone());
        let deck_manager = DeckProfileManager::with_starter_profiles(player_school);
        let quiver = SideboardQuiver::with_starter_kit(player_school);
        let pet_arbiter = PetAndCantripArbiter::new(
            PetCombatState::starter_blade_pet(player_school),
            CantripEnergyPool::default(),
            config.cantrip_config.clone(),
        );
        let fishing_orchestrator =
            FishingSessionOrchestrator::new(config.fishing_config.clone(), 50, 100);
        let pet_pavilion_orchestrator =
            PetPavilionOrchestrator::new(config.pet_pavilion_config.clone(), Vec::new());
        let silver_chest_orchestrator =
            SilverChestOrchestrator::new(config.silver_chest_config.clone());
        let reagent_collector = ReagentAndLootCollector::new(config.reagent_config.clone());
        let bazaar_crafting_orchestrator =
            BazaarAndCraftingOrchestrator::new(config.bazaar_crafting_config.clone());
        let gardening_orchestrator =
            GardeningSessionOrchestrator::new(config.gardening_config.clone());
        let housing_engine = CastleHousingAndPlotEngine::new(config.housing_config.clone());
        let castle_magic_orchestrator =
            CastleMagicAndEstateOrchestrator::new(config.castle_magic_config.clone());

        Self {
            config,
            state: EngineState::Initializing,
            supervisor,
            combat_orchestrator,
            nav_orchestrator,
            dialogue_sm: DialogueStateMachine::default(),
            current_zone: ZONE_HEADMASTER_OFFICE.to_string(),
            route_synthesizer: QuestRouteSynthesizer::new(),
            active_quest: None,
            active_chain: None,
            active_route: None,
            objective_executor: None,
            vitals_recovery,
            teleport_gatekeeper,
            deck_manager,
            quiver,
            pet_arbiter,
            fishing_orchestrator,
            pet_pavilion_orchestrator,
            silver_chest_orchestrator,
            reagent_collector,
            bazaar_crafting_orchestrator,
            active_crafting_recipe: None,
            active_crafting_station: None,
            gardening_orchestrator,
            housing_engine,
            active_seed_spec: None,
            castle_magic_orchestrator,
            safety_veto: SafetyVetoFilter::default(),
            subsystem_registry: SubsystemRegistry::new(),
            interlock_engine: None,
            active_folio: None,
            last_step_time_ms: 0.0,
            cycle_counter: 0,
            encounters_completed: 0,
            was_in_combat: false,
            vitals_unread_since_ms: None,
            last_health: None,
            last_mana: None,
            capabilities: crate::module_registries::registry(),
            refused_call: None,
        }
    }

    /// Attaches an active Spellbook folio and initializes the Studio 5000 ladder interlock engine.
    pub fn with_ladder_interlocks(mut self, folio: SpellbookFolio) -> Self {
        self.interlock_engine = Some(LadderInterlockEngine::new());
        self.active_folio = Some(folio);
        self
    }

    /// Updates or replaces the active Spellbook folio.
    pub fn set_folio(&mut self, folio: SpellbookFolio) {
        if self.interlock_engine.is_none() {
            self.interlock_engine = Some(LadderInterlockEngine::new());
        }
        self.active_folio = Some(folio);
    }

    pub fn interlock_engine(&self) -> Option<&LadderInterlockEngine> {
        self.interlock_engine.as_ref()
    }

    pub fn interlock_engine_mut(&mut self) -> Option<&mut LadderInterlockEngine> {
        self.interlock_engine.as_mut()
    }

    /// Sets the active world navigation waypoint path.
    pub fn set_navigation_path(&mut self, waypoints: Vec<Vec2D>, now_ms: f64) {
        self.nav_orchestrator.set_path(waypoints, now_ms);
        if self.state == EngineState::SessionCompleted || self.state == EngineState::Initializing {
            self.state = EngineState::FreeRoamNavigation;
        }
    }

    /// Advances the engine cycle by host clock time `now_ms`.
    ///
    /// Manages supervisory safety gating, multiplexes between combat and navigation,
    /// monitors vitals safety, and collects physical actuation events.
    pub fn step(
        &mut self,
        now_ms: f64,
        visual: VisualReflexInput,
        current_pose: Option<&Pose2D>,
        hazards: &[MobHazard],
        pips: Option<&CombatPips>,
        hand: Option<&[CombatCardCandidate]>,
        player: Option<&CombatantState>,
        enemies: Option<&[CombatantState]>,
        is_focused: bool,
        human_mouse_moved: bool,
        verified: bool,
    ) -> EngineCycleOutput {
        self.cycle_counter += 1;
        let mut events = Vec::new();

        // 0. Ladder Logic Interlock Scan Cycle
        let delta_time_ms = if self.last_step_time_ms > 0.0 {
            (now_ms - self.last_step_time_ms).clamp(0.0, 1000.0)
        } else {
            50.0
        };
        self.last_step_time_ms = now_ms;

        // Owner rule (2026-12-03): with health or mana unknown the engine may roam but must not
        // engage in combat. Only `visual` counts as a reading; `player` may be a stand-in the host
        // built for the evaluator. Loading and unfocused frames have no HUD to read.
        // A brief loss is not unknown: a recent reading carries over until it ages out, the engine
        // spends a turn, or someone else may have been playing.
        if !is_focused || human_mouse_moved {
            self.last_health = None;
            self.last_mana = None;
        } else if !visual.is_loading {
            if let Some(ratio) = visual.health_ratio {
                self.last_health = Some((ratio, now_ms));
            }
            if let Some(ratio) = visual.mana_ratio {
                self.last_mana = Some((ratio, now_ms));
            }
        }
        let recent = |last: Option<(f64, f64)>| {
            last.is_some_and(|(_, at)| (0.0..=VITALS_CARRY_MS).contains(&(now_ms - at)))
        };
        let vitals_known = (visual.health_ratio.is_some() || recent(self.last_health))
            && (visual.mana_ratio.is_some() || recent(self.last_mana));
        let vitals_read = visual.health_ratio.is_some() && visual.mana_ratio.is_some();
        let vitals_unreadable_ms = if vitals_read || visual.is_loading || !is_focused {
            self.vitals_unread_since_ms = None;
            None
        } else {
            let since = *self.vitals_unread_since_ms.get_or_insert(now_ms);
            Some((now_ms - since).max(0.0))
        };
        let mut engagement_held = false;

        let interlock_decision = if let (Some(ref mut interlock), Some(ref folio)) =
            (&mut self.interlock_engine, &self.active_folio)
        {
            let pips_val = pips.map_or(0, |p| p.regular_pips + p.power_pips);
            let round_val = self.combat_orchestrator.current_round();
            let is_arrived = self.nav_orchestrator.is_arrived();

            interlock.tag_db_mut().sync_telemetry(
                visual,
                is_focused,
                hazards.len(),
                is_arrived,
                round_val,
                pips_val,
            );

            let dec = interlock.scan_folio(folio, delta_time_ms);
            if dec.force_pause {
                self.supervisor.explicit_pause(now_ms);
            }
            if dec.force_flee && visual.in_combat {
                let _ = self.combat_orchestrator.trigger_manual_flee(now_ms, None);
            }
            Some(dec)
        } else {
            None
        };

        // 1. Supervisory pause evaluation
        if !is_focused {
            self.supervisor
                .implicit_pause(PauseTrigger::FocusLost, now_ms);
        } else if visual.is_loading {
            self.supervisor
                .implicit_pause(PauseTrigger::Loading, now_ms);
        } else if human_mouse_moved {
            self.supervisor
                .implicit_pause(PauseTrigger::MouseActivity, now_ms);
        } else if !verified {
            self.supervisor
                .implicit_pause(PauseTrigger::VerificationLost, now_ms);
        }

        self.supervisor.observe(now_ms, verified, false);
        let may_dispatch = self.supervisor.may_dispatch(verified, false);

        let mut combat_phase = None;
        let mut combat_decision = None;
        let mut combat_action_submitted = false;
        let mut teleport_dispatched = None;
        let mut tc_demand = None;
        let mut pet_decision = None;
        let mut fishing_phase = None;
        let mut fishing_step_output = None;
        let mut pet_training_phase = None;
        let mut pet_training_step = None;
        let mut silver_chest_phase = None;
        let mut silver_chest_step_output = None;
        let mut bazaar_crafting_phase = None;
        let mut bazaar_crafting_step_output = None;
        let mut gardening_phase = None;
        let mut gardening_step_output = None;
        let mut housing_phase = None;
        let mut housing_step_output = None;
        let mut castle_magic_phase = None;
        let mut castle_magic_step_output = None;
        let mut world_interact = None;
        let mut crown_purchase_blocked = false;

        // 1b. Unconditional global safety veto (Crown Shop & volume exclusions)
        if let maelstrom_core::safety_veto::SafetyVetoOutcome::Vetoed { dismiss_events, .. } = self
            .safety_veto
            .evaluate_prompt(visual.prompt_text.as_ref().map(|b| b.as_str()))
        {
            crown_purchase_blocked = true;
            events.extend(dismiss_events);
        }

        // 2. Safety pause gate handling
        if !may_dispatch {
            self.state = EngineState::SupervisorPaused;

            // Ensure navigation keys are immediately released during pause
            events.extend(self.nav_orchestrator.cancel());

            return EngineCycleOutput {
                state: self.state,
                supervisor_state: self.supervisor.state(),
                events,
                in_combat: visual.in_combat,
                is_loading: visual.is_loading,
                health_ratio: visual.health_ratio,
                mana_ratio: visual.mana_ratio,
                vitals_unreadable_ms,
                engagement_held: false,
                vitals_estimated: false,
                combat_round: self.combat_orchestrator.current_round(),
                current_waypoint_index: self.nav_orchestrator.current_waypoint_index(),
                is_arrived: self.nav_orchestrator.is_arrived(),
                interlock_decision,
                combat_phase: None,
                combat_decision: None,
                combat_action_submitted: false,
                dialogue_state: if self.dialogue_sm.state != DialogueState::Idle {
                    Some(self.dialogue_sm.state.clone())
                } else {
                    None
                },
                objective_progress: self
                    .objective_executor
                    .as_ref()
                    .map(|oe| (oe.current_count(), oe.required_count())),
                objective_satisfied: self
                    .objective_executor
                    .as_ref()
                    .map_or(false, |oe| oe.is_satisfied()),
                available_potions: self.vitals_recovery.available_potions(),
                is_vitals_recovering: self.vitals_recovery.is_recovering(),
                teleport_action: None,
                active_mark_zone: self
                    .teleport_gatekeeper
                    .active_mark()
                    .map(|m| m.zone.clone()),
                active_deck_profile: self.deck_manager.active_profile_tag(),
                sideboard_tc_count: self.quiver.total_cards(),
                tc_demand: None,
                pet_decision: None,
                cantrip_decision: None,
                fishing_phase: if self.fishing_orchestrator.phase() != FishingSessionPhase::Inactive
                {
                    Some(self.fishing_orchestrator.phase())
                } else {
                    None
                },
                fishing_step: None,
                pet_training_phase: if self.pet_pavilion_orchestrator.phase()
                    != PetTrainingPhase::Inactive
                {
                    Some(self.pet_pavilion_orchestrator.phase())
                } else {
                    None
                },
                pet_training_step: None,
                silver_chest_phase: if *self.silver_chest_orchestrator.phase()
                    != SilverChestPhase::Inactive
                {
                    Some(self.silver_chest_orchestrator.phase().clone())
                } else {
                    None
                },
                silver_chest_step: None,
                bazaar_crafting_phase: if self.bazaar_crafting_orchestrator.phase()
                    != BazaarAndCraftingPhase::Inactive
                {
                    Some(self.bazaar_crafting_orchestrator.phase())
                } else {
                    None
                },
                bazaar_crafting_step: None,
                gardening_phase: if self.gardening_orchestrator.phase()
                    != GardeningSessionPhase::Inactive
                {
                    Some(self.gardening_orchestrator.phase())
                } else {
                    None
                },
                gardening_step: None,
                housing_phase: if self.housing_engine.phase() != HousingSessionPhase::Inactive {
                    Some(self.housing_engine.phase())
                } else {
                    None
                },
                housing_step: None,
                castle_magic_phase: if self.castle_magic_orchestrator.phase()
                    != CastleMagicPhase::Inactive
                {
                    Some(self.castle_magic_orchestrator.phase())
                } else {
                    None
                },
                castle_magic_step: None,
                world_interact: None,
                crown_purchase_blocked: false,
            };
        }

        // 3. Mode Multiplexing: Combat vs Dialogue vs Fishing vs Pet Training vs Navigation
        if visual.in_combat {
            // Combat Active: Navigation, dialogue, fishing, pet training, and silver chest must be fully disarmed
            if self.fishing_orchestrator.phase() != FishingSessionPhase::Inactive {
                events.extend(self.fishing_orchestrator.stop());
            }
            if self.pet_pavilion_orchestrator.phase() != PetTrainingPhase::Inactive {
                events.extend(self.pet_pavilion_orchestrator.stop());
            }
            if *self.silver_chest_orchestrator.phase() != SilverChestPhase::Inactive {
                events.extend(self.silver_chest_orchestrator.stop());
            }
            if self.bazaar_crafting_orchestrator.phase() != BazaarAndCraftingPhase::Inactive {
                self.stop_crafting();
            }
            if self.gardening_orchestrator.phase() != GardeningSessionPhase::Inactive {
                self.stop_gardening();
            }
            if self.housing_engine.phase() != HousingSessionPhase::Inactive {
                self.stop_housing_plot();
            }
            if self.castle_magic_orchestrator.phase() != CastleMagicPhase::Inactive {
                events.extend(self.stop_castle_magic());
            }
            if !self.was_in_combat {
                events.extend(self.nav_orchestrator.cancel());
                self.was_in_combat = true;
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }

            self.state = EngineState::TurnBasedCombat;

            let fallback_cards = if hand.is_none() {
                self.deck_manager
                    .active_profile()
                    .map(|p| p.to_candidate_cards())
            } else {
                None
            };
            // With no hand the orchestrator waits at TurnReady and plans no card or pass. Flee
            // judges observed health only, so lost data never starts one.
            engagement_held = !vitals_known;
            let effective_hand = if vitals_known {
                hand.or(fallback_cards.as_deref())
            } else {
                None
            };

            let called = self.capabilities.call_mut::<TurnExecute, _>(
                &mut self.combat_orchestrator,
                TurnExecutionRequest {
                    now_ms,
                    in_combat_visual: true,
                    health_ratio: visual.health_ratio,
                    pips,
                    hand: effective_hand,
                    player,
                    enemies,
                    supervisor: &self.supervisor,
                    is_verified: verified,
                },
            );
            self.refused_call = called.as_ref().err().copied();
            match called {
                Ok(combat_step) => {
                    combat_phase = Some(combat_step.phase);
                    combat_decision = combat_step.active_decision;
                    combat_action_submitted = combat_step.action_submitted;
                    if combat_action_submitted {
                        // The round now resolves: damage and mana spent are unseen until read again.
                        self.last_health = None;
                        self.last_mana = None;
                    }
                    events.extend(combat_step.events);
                }
                Err(_) => events.extend(self.combat_orchestrator.abort()),
            }

            if let (Some(cur_pips), Some(cur_hand), Some(cur_player), Some(cur_enemies)) =
                (pips, effective_hand, player, enemies)
            {
                let gear_mult = self.combat_orchestrator.evaluator().gear_damage_multiplier;
                tc_demand = TcDrawEvaluator::evaluate_demand(
                    &self.config.tc_policy_config,
                    &self.quiver,
                    cur_pips,
                    cur_hand,
                    cur_player,
                    cur_enemies,
                    gear_mult,
                )
                .map(|d| d.category);

                let planned_card_type = match &combat_decision {
                    Some(CombatDecision::PlayCard { spell_name, .. }) => {
                        effective_hand.and_then(|h| {
                            h.iter()
                                .find(|c| c.name == *spell_name)
                                .map(|c| c.card_type)
                        })
                    }
                    _ => None,
                };

                let round = self.combat_orchestrator.current_round();
                let pet_eval = self.pet_arbiter.evaluate_pet_combat_turn(
                    round,
                    cur_player,
                    cur_enemies,
                    planned_card_type,
                );
                if !matches!(pet_eval, PetWillCastDecision::Hold { .. }) {
                    pet_decision = Some(pet_eval);
                }
            }
        } else if self.state == EngineState::AcousticFishing
            || self.fishing_orchestrator.phase() != FishingSessionPhase::Inactive
        {
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }
            events.extend(self.nav_orchestrator.cancel());
            self.state = EngineState::AcousticFishing;
            let current_energy = self.fishing_orchestrator.state_machine().current_energy;
            let called = self.capabilities.call_mut::<FishingStep, _>(
                &mut self.fishing_orchestrator,
                FishingStepRequest {
                    now_ms,
                    current_energy,
                    audio_cue: None,
                    target_fish: None,
                    reward_dialog_visible: false,
                    supervisor: &self.supervisor,
                    verified,
                },
            );
            self.refused_call = called.as_ref().err().copied();
            match called {
                Ok(fish_step) => {
                    fishing_phase = Some(fish_step.phase);
                    events.extend(fish_step.events.clone());
                    fishing_step_output = Some(fish_step);
                }
                Err(_) => events.extend(self.fishing_orchestrator.stop()),
            }
        } else if self.state == EngineState::PetPavilionTraining
            || self.pet_pavilion_orchestrator.phase() != PetTrainingPhase::Inactive
        {
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }
            events.extend(self.nav_orchestrator.cancel());
            self.state = EngineState::PetPavilionTraining;
            let current_energy = self
                .pet_pavilion_orchestrator
                .config()
                .pet_age
                .energy_cost();
            let train_step = self.pet_pavilion_orchestrator.step(
                now_ms,
                current_energy,
                false,
                false,
                false,
                &self.supervisor,
                verified,
            );
            pet_training_phase = Some(train_step.phase);
            events.extend(train_step.events.clone());
            pet_training_step = Some(train_step);
        } else if self.state == EngineState::SilverChestPuzzle
            || *self.silver_chest_orchestrator.phase() != SilverChestPhase::Inactive
        {
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }
            events.extend(self.nav_orchestrator.cancel());
            self.state = EngineState::SilverChestPuzzle;
            let called = self.capabilities.call_mut::<SilverChestStep, _>(
                &mut self.silver_chest_orchestrator,
                SilverChestStepRequest {
                    now_ms,
                    puzzle_screen_visible: false,
                    reward_screen_visible: false,
                    supervisor: &self.supervisor,
                    verified,
                },
            );
            self.refused_call = called.as_ref().err().copied();
            match called {
                Ok(chest_step) => {
                    silver_chest_phase = Some(chest_step.phase.clone());
                    events.extend(chest_step.events.clone());
                    silver_chest_step_output = Some(chest_step);
                }
                Err(_) => events.extend(self.silver_chest_orchestrator.stop()),
            }
        } else if self.state == EngineState::BazaarAndCrafting
            || self.bazaar_crafting_orchestrator.phase() != BazaarAndCraftingPhase::Inactive
        {
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }
            events.extend(self.nav_orchestrator.cancel());
            self.state = EngineState::BazaarAndCrafting;
            let prompt_text = visual.prompt_text.as_ref().map(|b| b.as_str());
            let called = self.capabilities.call_mut::<CraftStep, _>(
                &mut self.bazaar_crafting_orchestrator,
                CraftStepRequest {
                    now_ms,
                    prompt_text,
                    target_recipe: self.active_crafting_recipe.as_ref(),
                    current_station: self.active_crafting_station,
                    supervisor: &self.supervisor,
                    verified,
                },
            );
            self.refused_call = called.as_ref().err().copied();
            if let Ok(craft_step) = called {
                bazaar_crafting_phase = Some(craft_step.phase);
                events.extend(craft_step.events.clone());
                if craft_step.crown_blocked {
                    crown_purchase_blocked = true;
                }
                bazaar_crafting_step_output = Some(craft_step);
            }
        } else if self.state == EngineState::GardeningMaintenance
            || self.gardening_orchestrator.phase() != GardeningSessionPhase::Inactive
        {
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }
            events.extend(self.nav_orchestrator.cancel());
            self.state = EngineState::GardeningMaintenance;
            let prompt_text = visual.prompt_text.as_ref().map(|b| b.as_str());
            let current_energy = self.cantrip_energy().0;
            let called = self.capabilities.call_mut::<GardenStep, _>(
                &mut self.gardening_orchestrator,
                GardenStepRequest {
                    now_ms,
                    current_energy,
                    prompt_text,
                    supervisor: &self.supervisor,
                    verified,
                },
            );
            self.refused_call = called.as_ref().err().copied();
            if let Ok(garden_step) = called {
                gardening_phase = Some(garden_step.phase);
                events.extend(garden_step.events.clone());
                if garden_step.crown_blocked {
                    crown_purchase_blocked = true;
                }
                gardening_step_output = Some(garden_step);
            }
        } else if self.state == EngineState::CastleHousingPlot
            || self.housing_engine.phase() != HousingSessionPhase::Inactive
        {
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }
            events.extend(self.nav_orchestrator.cancel());
            self.state = EngineState::CastleHousingPlot;
            let prompt_text = visual.prompt_text.as_ref().map(|b| b.as_str());
            let current_energy = self.cantrip_energy().0;
            let called = self.capabilities.call_mut::<PlantingStep, _>(
                &mut self.housing_engine,
                PlantingStepRequest {
                    now_ms,
                    current_energy,
                    prompt_text,
                    target_seed: self.active_seed_spec.as_ref(),
                    supervisor: &self.supervisor,
                    verified,
                },
            );
            self.refused_call = called.as_ref().err().copied();
            if let Ok(house_step) = called {
                housing_phase = Some(house_step.phase);
                events.extend(house_step.events.clone());
                if house_step.crown_blocked {
                    crown_purchase_blocked = true;
                }
                housing_step_output = Some(house_step);
            }
        } else if self.state == EngineState::CastleMagicEstate
            || self.castle_magic_orchestrator.phase() != CastleMagicPhase::Inactive
        {
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }
            events.extend(self.nav_orchestrator.cancel());
            self.state = EngineState::CastleMagicEstate;
            let prompt_text = visual.prompt_text.as_ref().map(|b| b.as_str());
            let player_pos = current_pose.map(|p| (p.x, p.y, 0.0));
            let called = self.capabilities.call_mut::<CastleMagicStep, _>(
                &mut self.castle_magic_orchestrator,
                CastleMagicStepRequest {
                    now_ms,
                    player_pos,
                    prompt_text,
                    supervisor: &self.supervisor,
                    verified,
                },
            );
            self.refused_call = called.as_ref().err().copied();
            match called {
                Ok(magic_step) => {
                    castle_magic_phase = Some(magic_step.phase);
                    events.extend(magic_step.events.clone());
                    if magic_step.crown_blocked {
                        crown_purchase_blocked = true;
                    }
                    castle_magic_step_output = Some(magic_step);
                }
                Err(_) => events.extend(self.castle_magic_orchestrator.stop()),
            }
        } else if let Some(sub_res) =
            if !crown_purchase_blocked && !self.subsystem_registry.is_empty() {
                let ctx = PerceptionContext {
                    now_ms,
                    player_pose: current_pose,
                    prompt_text: visual.prompt_text.as_ref().map(|b| b.as_str()),
                    in_combat: visual.in_combat,
                    is_loading: visual.is_loading,
                    health_ratio: visual.health_ratio,
                    mana_ratio: visual.mana_ratio,
                    current_energy: self.cantrip_energy().0,
                    // VisualReflexInput has no qualified combat-fact source yet; adapters must not
                    // fabricate pips, hand, player or enemies from visual-only observations.
                    combat_pips: None,
                    combat_hand: None,
                    combat_player: None,
                    combat_enemies: None,
                    verified,
                };
                self.subsystem_registry.step_highest_priority(
                    &ctx,
                    &self.supervisor,
                    &mut self.safety_veto,
                )
            } else {
                None
            }
        {
            if sub_res.telemetry.subsystem_name == "safety_veto" {
                crown_purchase_blocked = true;
            }
            events.extend(sub_res.events);
        } else if visual.in_dialogue || visual.interact_prompt {
            // NPC Dialogue Interaction
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );
            }

            // Disarm navigation keys while conversing
            events.extend(self.nav_orchestrator.cancel());
            self.state = EngineState::NpcDialogueInteraction;

            if visual.interact_prompt {
                let prompt_text = visual
                    .prompt_text
                    .as_ref()
                    .map(|b| b.as_str())
                    .unwrap_or("Press X to Talk");
                let (kind, prompt_events) = self.reagent_collector.handle_interact_prompt(
                    prompt_text,
                    now_ms,
                    &self.supervisor,
                    verified,
                );
                world_interact = kind.clone();

                if let Some(WorldInteractKind::CrownShopPurchase { .. }) = kind {
                    crown_purchase_blocked = true;
                    events.extend(prompt_events);
                } else if let Some(
                    WorldInteractKind::ReagentHarvest { .. } | WorldInteractKind::WoodenChestLoot,
                ) = kind
                {
                    events.extend(prompt_events);
                    let gather_satisfied = if let Some(ref mut oe) = self.objective_executor {
                        oe.record_interact_gathered(1)
                    } else {
                        false
                    };
                    if gather_satisfied && self.active_chain.is_some() {
                        self.advance_quest_chain(current_pose, now_ms);
                    }
                } else if !vitals_read && !matches!(kind, Some(WorldInteractKind::NpcTalk { .. })) {
                    // A sigil or other unclassified object can start a fight.
                    engagement_held = true;
                } else {
                    self.dialogue_sm.on_prompt_detected(prompt_text);
                    if let Some(_proposal) = self.dialogue_sm.dispatch_interact() {
                        events.push(InputEvent::KeyDown { key_code: 0x58 }); // VK_X
                        events.push(InputEvent::Sleep { duration_ms: 100 });
                        events.push(InputEvent::KeyUp { key_code: 0x58 });

                        // Record interact gathering if active objective is InteractGather
                        let gather_satisfied = if let Some(ref mut oe) = self.objective_executor {
                            oe.record_interact_gathered(1)
                        } else {
                            false
                        };
                        if gather_satisfied && self.active_chain.is_some() {
                            self.advance_quest_chain(current_pose, now_ms);
                        }
                    }
                }
            } else if visual.in_dialogue {
                if self.dialogue_sm.state == DialogueState::Idle {
                    self.dialogue_sm.on_prompt_detected("Press X to Talk");
                    let _ = self.dialogue_sm.dispatch_interact();
                }
                // Advance dialogue with Spacebar
                events.push(InputEvent::KeyDown { key_code: 0x20 }); // VK_SPACE
                events.push(InputEvent::Sleep { duration_ms: 100 });
                events.push(InputEvent::KeyUp { key_code: 0x20 });
            }
        } else {
            // Out of Combat and Dialogue
            if self.was_in_combat {
                self.was_in_combat = false;
                self.encounters_completed += 1;
                let _ = self.combat_orchestrator.step(
                    now_ms,
                    false,
                    visual.health_ratio,
                    None,
                    None,
                    None,
                    None,
                    &self.supervisor,
                    verified,
                );

                // Record mob defeat on objective executor
                let defeat_satisfied = if let Some(ref mut oe) = self.objective_executor {
                    oe.record_combat_victory(1)
                } else {
                    false
                };
                if defeat_satisfied && self.active_chain.is_some() {
                    self.advance_quest_chain(current_pose, now_ms);
                }
            }
            if self.dialogue_sm.state != DialogueState::Idle {
                self.dialogue_sm.finish_interaction();
            }

            // Landmark exploration evaluation
            if let (Some(pose), Some(ref mut oe)) = (current_pose, &mut self.objective_executor) {
                if oe.evaluate_arrival(pose, 50.0) && self.active_chain.is_some() {
                    self.advance_quest_chain(Some(pose), now_ms);
                }
            }

            // Vitals safety gate check
            let health_safe = visual
                .health_ratio
                .map_or(true, |h| h >= self.config.min_safe_health_ratio);
            let mana_safe = visual
                .mana_ratio
                .map_or(true, |m| m >= self.config.min_safe_mana_ratio);

            if !health_safe || !mana_safe || self.vitals_recovery.is_recovering() {
                let recovery_action = self.vitals_recovery.step(
                    now_ms,
                    visual.health_ratio,
                    visual.mana_ratio,
                    &self.current_zone,
                    current_pose,
                    self.active_route.as_ref(),
                    &self.route_synthesizer,
                );

                match recovery_action {
                    RecoveryCycleAction::DrinkPotion {
                        events: potion_events,
                        ..
                    } => {
                        events.extend(self.nav_orchestrator.cancel());
                        events.extend(potion_events);
                        self.state = EngineState::VitalRecoveryGated;
                    }
                    RecoveryCycleAction::DivertToRefill { refill_route } => {
                        self.nav_orchestrator
                            .set_path(refill_route.waypoints.clone(), now_ms);
                        self.active_route = Some(refill_route);
                        self.state = EngineState::VitalRecoveryGated;
                        if let Some(pose) = current_pose {
                            let nav_step = self.nav_orchestrator.step(
                                now_ms,
                                pose,
                                false,
                                hazards,
                                &self.supervisor,
                                verified,
                            );
                            events.extend(nav_step.events);
                        }
                    }
                    RecoveryCycleAction::ExecuteRefill {
                        events: refill_events,
                    } => {
                        events.extend(self.nav_orchestrator.cancel());
                        events.extend(refill_events);
                        self.state = EngineState::VitalRecoveryGated;
                    }
                    RecoveryCycleAction::ResumeQuest { restored_route } => {
                        self.nav_orchestrator
                            .set_path(restored_route.waypoints.clone(), now_ms);
                        self.active_route = Some(restored_route);
                        self.state = EngineState::FreeRoamNavigation;
                        if let Some(pose) = current_pose {
                            let nav_step = self.nav_orchestrator.step(
                                now_ms,
                                pose,
                                false,
                                hazards,
                                &self.supervisor,
                                verified,
                            );
                            events.extend(nav_step.events);
                        }
                    }
                    RecoveryCycleAction::None => {
                        if self.vitals_recovery.is_recovering() {
                            self.state = EngineState::VitalRecoveryGated;
                            if let Some(pose) = current_pose {
                                if !self.nav_orchestrator.is_arrived() {
                                    let nav_step = self.nav_orchestrator.step(
                                        now_ms,
                                        pose,
                                        false,
                                        hazards,
                                        &self.supervisor,
                                        verified,
                                    );
                                    events.extend(nav_step.events);
                                }
                            }
                        } else if self.nav_orchestrator.is_arrived() {
                            self.state = EngineState::SessionCompleted;
                        } else if let Some(pose) = current_pose {
                            self.state = EngineState::FreeRoamNavigation;
                            let nav_step = self.nav_orchestrator.step(
                                now_ms,
                                pose,
                                false,
                                hazards,
                                &self.supervisor,
                                verified,
                            );
                            events.extend(nav_step.events);
                        } else {
                            self.state = EngineState::Initializing;
                        }
                    }
                }
            } else if self.nav_orchestrator.is_arrived() {
                self.state = EngineState::SessionCompleted;
            } else if let Some(pose) = current_pose {
                self.state = EngineState::FreeRoamNavigation;

                // Check for pending fast travel in active route
                let pending_fast_travel = self.active_route.as_ref().and_then(|r| {
                    r.zone_hops
                        .first()
                        .filter(|hop| hop.starts_with("fast_travel_"))
                        .cloned()
                });

                if let Some(ref hop) = pending_fast_travel {
                    let (tp_type, key, dest_zone) = if hop == "fast_travel_recall_to_mark" {
                        let dest = self
                            .teleport_gatekeeper
                            .active_mark()
                            .map(|m| m.zone.clone())
                            .unwrap_or_else(|| self.current_zone.clone());
                        (
                            TeleportType::RecallToMark,
                            self.teleport_gatekeeper.config().recall_key_code,
                            dest,
                        )
                    } else if hop == "fast_travel_recall_to_dorm" {
                        (
                            TeleportType::RecallToDorm,
                            self.teleport_gatekeeper.config().dorm_key_code,
                            crate::quest_domain::ZONE_RAVENWOOD.to_string(),
                        )
                    } else {
                        (
                            TeleportType::RecallToCommons,
                            self.teleport_gatekeeper.config().commons_key_code,
                            crate::quest_domain::ZONE_COMMONS.to_string(),
                        )
                    };

                    events.extend(self.nav_orchestrator.cancel());
                    events.push(InputEvent::KeyDown { key_code: key });
                    events.push(InputEvent::Sleep { duration_ms: 100 });
                    events.push(InputEvent::KeyUp { key_code: key });

                    self.teleport_gatekeeper
                        .record_teleport_dispatched(now_ms, tp_type);
                    self.current_zone = dest_zone;
                    if let Some(ref mut r) = self.active_route {
                        if !r.zone_hops.is_empty() && r.zone_hops[0].starts_with("fast_travel_") {
                            r.zone_hops.remove(0);
                        }
                    }
                    teleport_dispatched = Some(tp_type);
                } else {
                    let nav_step = self.nav_orchestrator.step(
                        now_ms,
                        pose,
                        false,
                        hazards,
                        &self.supervisor,
                        verified,
                    );
                    events.extend(nav_step.events);
                }
            } else {
                self.state = EngineState::Initializing;
            }
        }

        let dialogue_state = if self.state == EngineState::NpcDialogueInteraction
            || self.dialogue_sm.state != DialogueState::Idle
        {
            Some(self.dialogue_sm.state.clone())
        } else {
            None
        };

        let (objective_progress, objective_satisfied) =
            if let Some(ref oe) = self.objective_executor {
                (
                    Some((oe.current_count(), oe.required_count())),
                    oe.is_satisfied(),
                )
            } else {
                (None, false)
            };

        EngineCycleOutput {
            state: self.state,
            supervisor_state: self.supervisor.state(),
            events,
            in_combat: visual.in_combat,
            is_loading: visual.is_loading,
            health_ratio: visual.health_ratio,
            mana_ratio: visual.mana_ratio,
            vitals_unreadable_ms,
            engagement_held,
            vitals_estimated: self.state == EngineState::TurnBasedCombat
                && vitals_known
                && !vitals_read,
            combat_round: self.combat_orchestrator.current_round(),
            current_waypoint_index: self.nav_orchestrator.current_waypoint_index(),
            is_arrived: self.nav_orchestrator.is_arrived(),
            interlock_decision,
            combat_phase,
            combat_decision,
            combat_action_submitted,
            dialogue_state,
            objective_progress,
            objective_satisfied,
            available_potions: self.vitals_recovery.available_potions(),
            is_vitals_recovering: self.vitals_recovery.is_recovering(),
            teleport_action: teleport_dispatched,
            active_mark_zone: self
                .teleport_gatekeeper
                .active_mark()
                .map(|m| m.zone.clone()),
            active_deck_profile: self.deck_manager.active_profile_tag(),
            sideboard_tc_count: self.quiver.total_cards(),
            tc_demand,
            pet_decision,
            cantrip_decision: None,
            fishing_phase,
            fishing_step: fishing_step_output,
            pet_training_phase,
            pet_training_step,
            silver_chest_phase,
            silver_chest_step: silver_chest_step_output,
            bazaar_crafting_phase,
            bazaar_crafting_step: bazaar_crafting_step_output,
            gardening_phase,
            gardening_step: gardening_step_output,
            housing_phase,
            housing_step: housing_step_output,
            castle_magic_phase,
            castle_magic_step: castle_magic_step_output,
            world_interact,
            crown_purchase_blocked,
        }
    }

    /// Emits emergency cancellation for all active subsystems and halts the engine.
    pub fn emergency_stop(&mut self, now_ms: f64) -> Vec<InputEvent> {
        let mut events = Vec::new();
        events.extend(self.nav_orchestrator.cancel());
        events.extend(self.fishing_orchestrator.stop());
        events.extend(self.pet_pavilion_orchestrator.stop());
        events.extend(self.silver_chest_orchestrator.stop());
        self.stop_crafting();
        self.stop_gardening();
        self.stop_housing_plot();
        events.extend(self.stop_castle_magic());
        events.extend(self.subsystem_registry.stop_all());
        self.supervisor.stop(now_ms);
        self.state = EngineState::Terminated;
        events
    }

    #[inline]
    pub fn state(&self) -> EngineState {
        self.state
    }

    #[inline]
    pub fn supervisor(&self) -> &DispatchSupervisor {
        &self.supervisor
    }

    #[inline]
    pub fn supervisor_mut(&mut self) -> &mut DispatchSupervisor {
        &mut self.supervisor
    }

    #[inline]
    pub fn combat_orchestrator(&self) -> &CombatSessionOrchestrator {
        &self.combat_orchestrator
    }

    #[inline]
    pub fn combat_orchestrator_mut(&mut self) -> &mut CombatSessionOrchestrator {
        &mut self.combat_orchestrator
    }

    #[inline]
    pub fn combat_phase(&self) -> CombatSessionPhase {
        self.combat_orchestrator.phase()
    }

    #[inline]
    pub fn combat_receipts(&self) -> &[RoundActionReceipt] {
        self.combat_orchestrator.receipts()
    }

    #[inline]
    pub fn nav_orchestrator(&self) -> &NavigationSessionOrchestrator {
        &self.nav_orchestrator
    }

    #[inline]
    pub fn nav_orchestrator_mut(&mut self) -> &mut NavigationSessionOrchestrator {
        &mut self.nav_orchestrator
    }

    #[inline]
    pub fn dialogue_state(&self) -> &DialogueState {
        &self.dialogue_sm.state
    }

    #[inline]
    pub fn dialogue_machine(&self) -> &DialogueStateMachine {
        &self.dialogue_sm
    }

    #[inline]
    pub fn dialogue_machine_mut(&mut self) -> &mut DialogueStateMachine {
        &mut self.dialogue_sm
    }

    #[inline]
    pub fn current_zone(&self) -> &str {
        &self.current_zone
    }

    #[inline]
    pub fn set_current_zone(&mut self, zone: impl Into<String>) {
        let z = zone.into();
        self.current_zone = crate::quest_domain::resolve_canonical_zone(&z)
            .unwrap_or_else(|| z.trim())
            .to_string();
    }

    #[inline]
    pub fn route_synthesizer(&self) -> &QuestRouteSynthesizer {
        &self.route_synthesizer
    }

    #[inline]
    pub fn active_chain(&self) -> Option<&QuestChain> {
        self.active_chain.as_ref()
    }

    #[inline]
    pub fn active_chain_mut(&mut self) -> Option<&mut QuestChain> {
        self.active_chain.as_mut()
    }

    #[inline]
    pub fn active_route(&self) -> Option<&QuestRoute> {
        self.active_route.as_ref()
    }

    #[inline]
    pub fn objective_executor(&self) -> Option<&QuestObjectiveExecutor> {
        self.objective_executor.as_ref()
    }

    #[inline]
    pub fn objective_executor_mut(&mut self) -> Option<&mut QuestObjectiveExecutor> {
        self.objective_executor.as_mut()
    }

    /// Synthesizes and loads a navigation route toward the given quest objective,
    /// automatically updating active quest, route, and navigation waypoints.
    pub fn load_quest_route(
        &mut self,
        fact: &W101QuestFact,
        current_pose: Option<&Pose2D>,
        now_ms: f64,
    ) -> Result<&QuestRoute, String> {
        let (route, _) = self.route_synthesizer.plan_route_with_fast_travel(
            fact,
            &self.current_zone,
            current_pose,
            &self.teleport_gatekeeper,
            now_ms,
            false,
        )?;
        if self.config.deck_profile_config.auto_switch_on_quest {
            let player_school = self.combat_orchestrator.evaluator().player_school;
            let rec = self.deck_manager.recommend_for_quest(fact, player_school);
            let _ = self.deck_manager.evaluate_and_switch(rec, false, true);
        }
        self.active_quest = Some(fact.clone());
        self.objective_executor = Some(QuestObjectiveExecutor::new(fact.clone()));
        self.set_navigation_path(route.waypoints.clone(), now_ms);
        Ok(self.active_route.insert(route))
    }

    /// Loads a multi-step quest chain DAG, planning and activating the first step's route.
    pub fn load_quest_chain(
        &mut self,
        chain: QuestChain,
        current_pose: Option<&Pose2D>,
        now_ms: f64,
    ) -> Result<&QuestRoute, String> {
        let first_step = chain
            .current_step()
            .cloned()
            .ok_or_else(|| "Empty quest chain".to_string())?;
        self.active_chain = Some(chain);
        self.load_quest_route(&first_step, current_pose, now_ms)
    }

    /// Advances the active quest chain to its next step, re-synthesizing the navigation route.
    pub fn advance_quest_chain(
        &mut self,
        current_pose: Option<&Pose2D>,
        now_ms: f64,
    ) -> Option<&QuestRoute> {
        let chain = self.active_chain.as_mut()?;
        if let Some(next_step) = chain.advance().cloned() {
            if self.config.deck_profile_config.auto_switch_on_quest {
                let player_school = self.combat_orchestrator.evaluator().player_school;
                let rec = self
                    .deck_manager
                    .recommend_for_quest(&next_step, player_school);
                let _ = self.deck_manager.evaluate_and_switch(rec, false, true);
            }
            self.active_quest = Some(next_step.clone());
            self.objective_executor = Some(QuestObjectiveExecutor::new(next_step.clone()));
            if let Ok((route, _)) = self.route_synthesizer.plan_route_with_fast_travel(
                &next_step,
                &self.current_zone,
                current_pose,
                &self.teleport_gatekeeper,
                now_ms,
                false,
            ) {
                self.set_navigation_path(route.waypoints.clone(), now_ms);
                self.active_route = Some(route);
                self.active_route.as_ref()
            } else {
                None
            }
        } else {
            // Chain completed
            self.active_quest = None;
            self.active_route = None;
            self.objective_executor = None;
            None
        }
    }

    #[inline]
    pub fn set_active_quest(&mut self, quest: W101QuestFact) {
        self.active_quest = Some(quest);
    }

    #[inline]
    pub fn active_quest(&self) -> Option<&W101QuestFact> {
        self.active_quest.as_ref()
    }

    #[inline]
    pub fn clear_active_quest(&mut self) {
        self.active_quest = None;
        self.active_chain = None;
        self.active_route = None;
        self.objective_executor = None;
    }

    /// Advances dialogue page by passing text and parameters through the state machine.
    pub fn on_dialogue_page(
        &mut self,
        text: impl Into<alloc::string::String>,
        is_final: bool,
        is_reward: bool,
        quest_title: &str,
    ) -> (Option<&'static str>, Vec<InputEvent>) {
        let proposal = self
            .dialogue_sm
            .on_dialogue_page(text, is_final, is_reward, quest_title);
        let mut events = Vec::new();
        if let Some(prop) = proposal {
            match prop {
                "PROPOSAL:Dialogue:AdvanceSpace" => {
                    events.push(InputEvent::KeyDown { key_code: 0x20 });
                    events.push(InputEvent::Sleep { duration_ms: 100 });
                    events.push(InputEvent::KeyUp { key_code: 0x20 });
                }
                "PROPOSAL:Dialogue:Accept" | "PROPOSAL:Dialogue:Complete" => {
                    events.push(InputEvent::KeyDown { key_code: 0x0D });
                    events.push(InputEvent::Sleep { duration_ms: 100 });
                    events.push(InputEvent::KeyUp { key_code: 0x0D });
                }
                _ => {}
            }
        }
        (proposal, events)
    }

    /// Finishes dialogue, resets dialogue state machine, and automatically advances
    /// the active quest chain if one is in progress.
    pub fn finish_dialogue(&mut self) {
        self.dialogue_sm.finish_interaction();
        if let Some(ref mut oe) = self.objective_executor {
            oe.mark_dialogue_finished();
        }
        if self.active_chain.is_some() {
            let now_ms = self.last_step_time_ms;
            self.advance_quest_chain(None, now_ms);
        }
    }

    #[inline]
    pub fn encounters_completed(&self) -> u32 {
        self.encounters_completed
    }

    #[inline]
    pub fn cycle_counter(&self) -> u64 {
        self.cycle_counter
    }

    #[inline]
    pub fn vitals_recovery(&self) -> &VitalsRecoveryManager {
        &self.vitals_recovery
    }

    #[inline]
    pub fn vitals_recovery_mut(&mut self) -> &mut VitalsRecoveryManager {
        &mut self.vitals_recovery
    }

    #[inline]
    pub fn available_potions(&self) -> u32 {
        self.vitals_recovery.available_potions()
    }

    #[inline]
    pub fn set_available_potions(&mut self, count: u32) {
        self.vitals_recovery.set_available_potions(count);
    }

    #[inline]
    pub fn teleport_gatekeeper(&self) -> &TeleportGatekeeper {
        &self.teleport_gatekeeper
    }

    #[inline]
    pub fn teleport_gatekeeper_mut(&mut self) -> &mut TeleportGatekeeper {
        &mut self.teleport_gatekeeper
    }

    #[inline]
    pub fn active_mark_zone(&self) -> Option<&str> {
        self.teleport_gatekeeper
            .active_mark()
            .map(|m| m.zone.as_str())
    }

    #[inline]
    pub fn deck_manager(&self) -> &DeckProfileManager {
        &self.deck_manager
    }

    #[inline]
    pub fn deck_manager_mut(&mut self) -> &mut DeckProfileManager {
        &mut self.deck_manager
    }

    #[inline]
    pub fn active_deck_profile(&self) -> DeckProfileTag {
        self.deck_manager.active_profile_tag()
    }

    #[inline]
    pub fn quiver(&self) -> &SideboardQuiver {
        &self.quiver
    }

    #[inline]
    pub fn quiver_mut(&mut self) -> &mut SideboardQuiver {
        &mut self.quiver
    }

    #[inline]
    pub fn sideboard_tc_count(&self) -> usize {
        self.quiver.total_cards()
    }

    #[inline]
    pub fn pet_arbiter(&self) -> &PetAndCantripArbiter {
        &self.pet_arbiter
    }

    #[inline]
    pub fn pet_arbiter_mut(&mut self) -> &mut PetAndCantripArbiter {
        &mut self.pet_arbiter
    }

    #[inline]
    pub fn pet_morale(&self) -> (u32, u32) {
        (
            self.pet_arbiter.pet_state.current_morale,
            self.pet_arbiter.pet_state.max_morale,
        )
    }

    #[inline]
    pub fn cantrip_energy(&self) -> (u32, u32) {
        (
            self.pet_arbiter.cantrip_pool.current_energy,
            self.pet_arbiter.cantrip_pool.max_energy,
        )
    }

    pub fn start_fishing(&mut self, now_ms: f64) {
        self.state = EngineState::AcousticFishing;
        self.fishing_orchestrator.start(now_ms);
    }

    pub fn stop_fishing(&mut self) -> Vec<InputEvent> {
        let events = self.fishing_orchestrator.stop();
        if self.state == EngineState::AcousticFishing {
            self.state = EngineState::FreeRoamNavigation;
        }
        events
    }

    #[inline]
    pub fn fishing_orchestrator(&self) -> &FishingSessionOrchestrator {
        &self.fishing_orchestrator
    }

    #[inline]
    pub fn fishing_orchestrator_mut(&mut self) -> &mut FishingSessionOrchestrator {
        &mut self.fishing_orchestrator
    }

    #[inline]
    pub fn fishing_phase(&self) -> FishingSessionPhase {
        self.fishing_orchestrator.phase()
    }

    #[inline]
    pub fn fishing_stats(&self) -> &FishingSessionStats {
        self.fishing_orchestrator.stats()
    }

    pub fn start_pet_training(&mut self, current_energy: u32, now_ms: f64) {
        self.state = EngineState::PetPavilionTraining;
        self.pet_pavilion_orchestrator
            .start_training(current_energy, now_ms);
    }

    pub fn stop_pet_training(&mut self) -> Vec<InputEvent> {
        let events = self.pet_pavilion_orchestrator.stop();
        if self.state == EngineState::PetPavilionTraining {
            self.state = EngineState::FreeRoamNavigation;
        }
        events
    }

    #[inline]
    pub fn pet_pavilion_orchestrator(&self) -> &PetPavilionOrchestrator {
        &self.pet_pavilion_orchestrator
    }

    #[inline]
    pub fn pet_pavilion_orchestrator_mut(&mut self) -> &mut PetPavilionOrchestrator {
        &mut self.pet_pavilion_orchestrator
    }

    #[inline]
    pub fn pet_training_phase(&self) -> PetTrainingPhase {
        self.pet_pavilion_orchestrator.phase()
    }

    pub fn start_silver_chest(
        &mut self,
        puzzle_hint: Option<SilverChestPuzzleType>,
        now_ms: f64,
    ) -> Result<(), &'static str> {
        self.state = EngineState::SilverChestPuzzle;
        self.silver_chest_orchestrator.start(puzzle_hint, now_ms)
    }

    pub fn stop_silver_chest(&mut self) -> Vec<InputEvent> {
        let events = self.silver_chest_orchestrator.stop();
        if self.state == EngineState::SilverChestPuzzle {
            self.state = EngineState::FreeRoamNavigation;
        }
        events
    }

    #[inline]
    pub fn silver_chest_orchestrator(&self) -> &SilverChestOrchestrator {
        &self.silver_chest_orchestrator
    }

    #[inline]
    pub fn silver_chest_orchestrator_mut(&mut self) -> &mut SilverChestOrchestrator {
        &mut self.silver_chest_orchestrator
    }

    #[inline]
    pub fn silver_chest_phase(&self) -> &SilverChestPhase {
        self.silver_chest_orchestrator.phase()
    }

    #[inline]
    pub fn reagent_collector(&self) -> &ReagentAndLootCollector {
        &self.reagent_collector
    }

    #[inline]
    pub fn reagent_collector_mut(&mut self) -> &mut ReagentAndLootCollector {
        &mut self.reagent_collector
    }

    #[inline]
    pub fn total_reagents_harvested(&self) -> u32 {
        self.reagent_collector.total_reagents_harvested()
    }

    #[inline]
    pub fn total_wooden_chests_opened(&self) -> u32 {
        self.reagent_collector.total_wooden_chests_opened()
    }

    #[inline]
    pub fn total_crown_purchases_blocked(&self) -> u32 {
        self.reagent_collector.total_crown_purchases_blocked()
    }

    pub fn start_crafting(&mut self, recipe: CraftingRecipe, station: CraftingStationKind) {
        self.state = EngineState::BazaarAndCrafting;
        self.active_crafting_recipe = Some(recipe);
        self.active_crafting_station = Some(station);
    }

    pub fn stop_crafting(&mut self) {
        self.active_crafting_recipe = None;
        self.active_crafting_station = None;
        if self.state == EngineState::BazaarAndCrafting {
            self.state = EngineState::FreeRoamNavigation;
        }
    }

    #[inline]
    pub fn bazaar_crafting_orchestrator(&self) -> &BazaarAndCraftingOrchestrator {
        &self.bazaar_crafting_orchestrator
    }

    #[inline]
    pub fn bazaar_crafting_orchestrator_mut(&mut self) -> &mut BazaarAndCraftingOrchestrator {
        &mut self.bazaar_crafting_orchestrator
    }

    #[inline]
    pub fn bazaar_crafting_phase(&self) -> BazaarAndCraftingPhase {
        self.bazaar_crafting_orchestrator.phase()
    }

    #[inline]
    pub fn total_items_crafted(&self) -> u32 {
        self.bazaar_crafting_orchestrator
            .stats()
            .total_items_crafted
    }

    #[inline]
    pub fn total_crown_speedups_blocked(&self) -> u32 {
        self.bazaar_crafting_orchestrator
            .stats()
            .total_crown_speedups_blocked
    }

    pub fn start_gardening(&mut self) {
        self.state = EngineState::GardeningMaintenance;
    }

    pub fn stop_gardening(&mut self) {
        if self.state == EngineState::GardeningMaintenance {
            self.state = EngineState::FreeRoamNavigation;
        }
    }

    #[inline]
    pub fn gardening_orchestrator(&self) -> &GardeningSessionOrchestrator {
        &self.gardening_orchestrator
    }

    #[inline]
    pub fn gardening_orchestrator_mut(&mut self) -> &mut GardeningSessionOrchestrator {
        &mut self.gardening_orchestrator
    }

    #[inline]
    pub fn gardening_phase(&self) -> GardeningSessionPhase {
        self.gardening_orchestrator.phase()
    }

    #[inline]
    pub fn total_mature_harvests(&self) -> u32 {
        self.gardening_orchestrator.stats().total_mature_harvests
    }

    #[inline]
    pub fn total_elder_harvests(&self) -> u32 {
        self.gardening_orchestrator.stats().total_elder_harvests
    }

    #[inline]
    pub fn total_needs_satisfied(&self) -> u32 {
        self.gardening_orchestrator.stats().total_needs_satisfied
    }

    pub fn start_housing_plot(&mut self, seed_spec: Option<SeedSpecification>) {
        self.state = EngineState::CastleHousingPlot;
        self.active_seed_spec = seed_spec;
    }

    pub fn stop_housing_plot(&mut self) {
        self.active_seed_spec = None;
        if self.state == EngineState::CastleHousingPlot {
            self.state = EngineState::FreeRoamNavigation;
        }
    }

    #[inline]
    pub fn housing_engine(&self) -> &CastleHousingAndPlotEngine {
        &self.housing_engine
    }

    #[inline]
    pub fn housing_engine_mut(&mut self) -> &mut CastleHousingAndPlotEngine {
        &mut self.housing_engine
    }

    #[inline]
    pub fn housing_phase(&self) -> HousingSessionPhase {
        self.housing_engine.phase()
    }

    #[inline]
    pub fn total_plots_tilled(&self) -> u32 {
        self.housing_engine.stats().total_plots_tilled
    }

    #[inline]
    pub fn total_seeds_planted(&self) -> u32 {
        self.housing_engine.stats().total_seeds_planted
    }

    #[inline]
    pub fn total_likes_placed(&self) -> u32 {
        self.housing_engine.stats().total_likes_placed
    }

    pub fn start_castle_magic(&mut self) {
        self.state = EngineState::CastleMagicEstate;
        self.castle_magic_orchestrator.start();
    }

    pub fn stop_castle_magic(&mut self) -> Vec<InputEvent> {
        let events = self.castle_magic_orchestrator.stop();
        if self.state == EngineState::CastleMagicEstate {
            self.state = EngineState::FreeRoamNavigation;
        }
        events
    }

    #[inline]
    pub fn castle_magic_orchestrator(&self) -> &CastleMagicAndEstateOrchestrator {
        &self.castle_magic_orchestrator
    }

    #[inline]
    pub fn castle_magic_orchestrator_mut(&mut self) -> &mut CastleMagicAndEstateOrchestrator {
        &mut self.castle_magic_orchestrator
    }

    #[inline]
    pub fn castle_magic_phase(&self) -> CastleMagicPhase {
        self.castle_magic_orchestrator.phase()
    }

    #[inline]
    pub fn total_triggers_actuated(&self) -> u32 {
        self.castle_magic_orchestrator
            .stats()
            .total_triggers_actuated
    }

    #[inline]
    pub fn total_tapestry_teleports(&self) -> u32 {
        self.castle_magic_orchestrator
            .stats()
            .total_tapestry_teleports
    }

    /// Registers a composable `DomainSubsystem` into the engine's priority registry.
    pub fn register_subsystem(&mut self, mut subsystem: Box<dyn DomainSubsystem>) {
        subsystem.adopt_capabilities(&self.capabilities);
        self.subsystem_registry.register(subsystem);
    }

    /// Takes the host's registry for the engine's own calls and its subsystems'.
    pub fn adopt_capabilities(&mut self, registry: &MasterRegistry) {
        self.capabilities = registry.clone();
        self.combat_orchestrator.set_capabilities(registry.clone());
        self.subsystem_registry.adopt_capabilities(registry);
    }

    /// The registry the engine calls through.
    pub fn capabilities(&self) -> &MasterRegistry {
        &self.capabilities
    }

    /// Why the engine's latest capability call was not made.
    pub fn refused_call(&self) -> Option<CallError> {
        self.refused_call
    }

    #[inline]
    pub fn subsystem_telemetry(&self) -> Vec<SubsystemTelemetry> {
        self.subsystem_registry.collect_telemetry()
    }

    #[inline]
    pub fn safety_veto(&self) -> &SafetyVetoFilter {
        &self.safety_veto
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_turn_evaluator::{MagicSchool, SpellCardType};
    use crate::pet_and_cantrip_arbiter::CantripChestType;
    use maelstrom_core::normalized_interaction::InteractionViewport;

    fn setup_test_engine() -> AutonomousGameEngine {
        let config = AutonomousEngineConfig::default();
        let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 1.2);
        let viewport = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(viewport);
        let mut engine =
            AutonomousGameEngine::new(config, evaluator, scaler, OperatingMode::Normal, 12345);
        engine.supervisor_mut().start(0.0);
        engine
    }

    fn sample_cards() -> Vec<CombatCardCandidate> {
        vec![CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0)]
    }

    fn sample_player() -> CombatantState {
        CombatantState::new(0, "Hero", MagicSchool::Fire, 500.0)
    }

    fn sample_enemies() -> Vec<CombatantState> {
        vec![CombatantState::new(
            0,
            "Gobbler Scout",
            MagicSchool::Ice,
            150.0,
        )]
    }

    #[test]
    fn test_engine_initialization() {
        let engine = setup_test_engine();
        assert_eq!(engine.state(), EngineState::Initializing);
        assert_eq!(engine.encounters_completed(), 0);
        assert_eq!(engine.cycle_counter(), 0);
    }

    #[test]
    fn test_free_roam_navigation_step() {
        let mut engine = setup_test_engine();

        let path = vec![Vec2D::new(0.0, 50.0), Vec2D::new(0.0, 100.0)];
        engine.set_navigation_path(path, 0.0);
        assert_eq!(engine.state(), EngineState::FreeRoamNavigation);

        let pose = Pose2D::from_degrees(0.0, 0.0, 90.0);
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));

        let out = engine.step(
            0.0,
            visual,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );

        assert_eq!(out.state, EngineState::FreeRoamNavigation);
        assert!(!out.events.is_empty());
        assert!(!out.in_combat);
    }

    #[test]
    fn test_combat_preemption_and_multiplexing() {
        let mut engine = setup_test_engine();

        let path = vec![Vec2D::new(100.0, 100.0)];
        engine.set_navigation_path(path, 0.0);

        let pose = Pose2D::from_degrees(0.0, 0.0, 45.0);

        // Tick 1: Free roam
        let visual_roam = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out1 = engine.step(
            0.0,
            visual_roam,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::FreeRoamNavigation);

        // Tick 2: Duel circle joined! (in_combat = true)
        let visual_combat = VisualReflexInput::new(true, false, true, Some(1.0), Some(1.0));
        let out2 = engine.step(
            50.0,
            visual_combat,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out2.state, EngineState::TurnBasedCombat);
        assert!(out2.in_combat);
        // Navigation keys should have been cancelled/released
        assert!(out2
            .events
            .iter()
            .any(|e| matches!(e, InputEvent::KeyUp { .. })));

        // Tick 3: Combat completes -> returns to roam
        let visual_after = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out3 = engine.step(
            5000.0,
            visual_after,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out3.state, EngineState::FreeRoamNavigation);
        assert_eq!(engine.encounters_completed(), 1);
    }

    #[test]
    fn test_supervisor_pause_on_loading_screen() {
        let mut engine = setup_test_engine();

        let pose = Pose2D::from_degrees(0.0, 0.0, 90.0);
        let visual_loading = VisualReflexInput::new(false, true, true, Some(1.0), Some(1.0));

        let out = engine.step(
            0.0,
            visual_loading,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out.state, EngineState::SupervisorPaused);
        assert!(out.is_loading);
        assert_eq!(out.supervisor_state, DispatchState::ImplicitlyPaused);
    }

    #[test]
    fn test_vital_recovery_gate() {
        let mut engine = setup_test_engine();

        let path = vec![Vec2D::new(0.0, 50.0)];
        engine.set_navigation_path(path, 0.0);

        let pose = Pose2D::from_degrees(0.0, 0.0, 90.0);
        // Low health (15% < min 25%)
        let visual_low = VisualReflexInput::new(false, false, true, Some(0.15), Some(1.0));

        let out = engine.step(
            0.0,
            visual_low,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out.state, EngineState::VitalRecoveryGated);
    }

    #[test]
    fn test_combat_encounter_card_cast_flow() {
        let mut engine = setup_test_engine();
        let cards = sample_cards();
        let player = sample_player();
        let enemies = sample_enemies();
        let pips = CombatPips::new(2, 0, 0);

        let visual_combat = VisualReflexInput::new(true, false, true, Some(1.0), Some(1.0));

        // Step 1: Enters combat -> WaitingForTurn
        let out1 = engine.step(
            0.0,
            visual_combat,
            None,
            &[],
            Some(&pips),
            Some(&cards),
            Some(&player),
            Some(&enemies),
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::TurnBasedCombat);
        assert_eq!(out1.combat_round, 1);

        // Step 2: Advances past turn stabilization delay (500ms) -> transitions to TurnReady
        let out2 = engine.step(
            600.0,
            visual_combat,
            None,
            &[],
            Some(&pips),
            Some(&cards),
            Some(&player),
            Some(&enemies),
            true,
            false,
            true,
        );
        assert_eq!(out2.state, EngineState::TurnBasedCombat);

        // Step 3: Turn ready -> Evaluates hand and prepares cast actuation
        let out3 = engine.step(
            650.0,
            visual_combat,
            None,
            &[],
            Some(&pips),
            Some(&cards),
            Some(&player),
            Some(&enemies),
            true,
            false,
            true,
        );
        assert_eq!(out3.state, EngineState::TurnBasedCombat);

        // Step 4: Actuation step -> TrajectoryStreamer emits mouse drag events
        let out4 = engine.step(
            700.0,
            visual_combat,
            None,
            &[],
            Some(&pips),
            Some(&cards),
            Some(&player),
            Some(&enemies),
            true,
            false,
            true,
        );
        assert_eq!(out4.state, EngineState::TurnBasedCombat);
        assert!(!out4.events.is_empty());
    }

    #[test]
    fn test_autonomous_engine_ladder_interlock_integration() {
        use crate::ladder_interlock_engine::{TAG_CMD_PAUSE, TAG_SYS_IN_COMBAT};
        use crate::spellbook_controller_schema::{
            CardSchool, LadderCoil, LadderContact, LadderRung, SpellbookCard,
        };

        let mut engine = setup_test_engine();

        // Attach Spellbook folio with an interlock card that pauses when combat starts
        let mut card =
            SpellbookCard::new("c_pause", "Combat Safety Pause", 0, 100, CardSchool::Myth);
        let rung = LadderRung::new(0, "Pause on Combat")
            .with_contact(LadderContact::Xic {
                tag: TAG_SYS_IN_COMBAT.into(),
            })
            .with_coil(LadderCoil::Ote {
                tag: TAG_CMD_PAUSE.into(),
            });
        card.add_rung(rung);

        let folio = SpellbookFolio::new(vec![card]);
        engine = engine.with_ladder_interlocks(folio);

        // When out of combat, interlock decision is not forcing pause
        let visual_safe = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let pose = Pose2D::new(0.0, 0.0, 0.0);
        let out1 = engine.step(
            100.0,
            visual_safe,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(
            out1.interlock_decision.as_ref().map(|d| d.force_pause),
            Some(false)
        );

        // When combat begins, ladder interlock fires CMD_PAUSE -> supervisor enters paused state
        let visual_combat = VisualReflexInput::new(true, false, true, Some(1.0), Some(1.0));
        let out2 = engine.step(
            200.0,
            visual_combat,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(
            out2.interlock_decision.as_ref().map(|d| d.force_pause),
            Some(true)
        );
        assert_eq!(out2.state, EngineState::SupervisorPaused);
    }

    #[test]
    fn test_dialogue_interaction_lifecycle_and_quest_handling() {
        let mut engine = setup_test_engine();

        // 1. Set an active quest fact
        let quest = W101QuestFact::parse_from_text(
            "Enrollment",
            "Talk to Headmaster Ambrose in The Commons",
            true,
            Some(180.0),
        )
        .expect("parsed quest fact");
        engine.set_active_quest(quest.clone());
        assert_eq!(engine.active_quest(), Some(&quest));

        let path = vec![Vec2D::new(0.0, 50.0)];
        engine.set_navigation_path(path, 0.0);
        let pose = Pose2D::new(0.0, 48.0, 0.0);

        // 2. Approach NPC: interact prompt appears ("Press X to Talk")
        let visual_prompt = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_dialogue(true, false);

        let out1 = engine.step(
            50.0,
            visual_prompt,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::NpcDialogueInteraction);
        // Emitted 'X' interact key pulse (0x58)
        assert!(out1
            .events
            .iter()
            .any(|e| matches!(e, InputEvent::KeyDown { key_code: 0x58 })));

        // 3. Dialogue opens (in_dialogue = true)
        let visual_dialogue = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_dialogue(false, true);

        let out2 = engine.step(
            150.0,
            visual_dialogue,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out2.state, EngineState::NpcDialogueInteraction);
        // Spacebar pulse emitted to advance dialogue (0x20)
        assert!(out2
            .events
            .iter()
            .any(|e| matches!(e, InputEvent::KeyDown { key_code: 0x20 })));

        // 4. Step dialogue page using helper
        let (proposal, evs) = engine.on_dialogue_page(
            "Welcome, young Wizard! Take this quest.",
            true,
            false,
            "Enrollment",
        );
        assert_eq!(proposal, Some("PROPOSAL:Dialogue:Accept"));
        assert!(!evs.is_empty());

        // 5. Dialogue closes: return to free-roam navigation
        let visual_roam = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out3 = engine.step(
            300.0,
            visual_roam,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out3.state, EngineState::FreeRoamNavigation);
        assert_eq!(engine.dialogue_state(), &DialogueState::Idle);
    }

    #[test]
    fn test_autonomous_engine_quest_chain_synthesis_and_progression() {
        let mut engine = setup_test_engine();
        assert_eq!(engine.current_zone(), "HeadmasterOffice");

        // 1. Load "The Lore of Magic" canonical starter chain
        let chain = lore_of_magic_chain();
        let initial_route = engine
            .load_quest_chain(chain, None, 0.0)
            .expect("Quest chain load should succeed");

        assert_eq!(initial_route.target_anchor_name, "Merle Ambrose");
        assert_eq!(initial_route.destination_zone, "HeadmasterOffice");
        assert_eq!(initial_route.zone_hops.len(), 0);
        assert_eq!(initial_route.waypoints.len(), 1);
        assert_eq!(engine.nav_orchestrator().waypoints().len(), 1);

        // 2. Simulate NPC dialogue interaction with Ambrose and finish dialogue
        engine
            .dialogue_machine_mut()
            .on_prompt_detected("Press X to Talk");
        let _ = engine.dialogue_machine_mut().dispatch_interact();
        let _ = engine.on_dialogue_page(
            "Greetings! Go speak with Bartleby the Grandfather Tree in Ravenwood.",
            true,
            false,
            "The Lore of Magic",
        );
        engine.finish_dialogue();

        // 3. Dialogue finish should automatically advance chain to step 2: Bartleby in Ravenwood
        let active_quest = engine
            .active_quest()
            .expect("Active quest should be present");
        assert_eq!(active_quest.target_entity_or_landmark, "Bartleby");

        let route = engine
            .active_route()
            .expect("Active route should be synthesized");
        assert_eq!(route.destination_zone, crate::quest_domain::ZONE_RAVENWOOD);
        assert_eq!(
            route.zone_hops,
            vec!["travel_office_to_commons", "travel_commons_to_ravenwood"]
        );
        assert_eq!(route.waypoints.len(), 3);
        assert_eq!(engine.nav_orchestrator().waypoints().len(), 3);

        // 4. Wizard travels through Commons and arrives in Ravenwood
        engine.set_current_zone("Ravenwood");
        assert_eq!(engine.current_zone(), crate::quest_domain::ZONE_RAVENWOOD);
        engine.finish_dialogue();

        // 5. Chain advances to step 3: return to Ambrose in HeadmasterOffice
        let final_step = engine
            .active_quest()
            .expect("Turn-in step should be present");
        assert_eq!(final_step.target_entity_or_landmark, "Merle Ambrose");
        let return_route = engine
            .active_route()
            .expect("Return route should be synthesized");
        assert_eq!(
            return_route.destination_zone,
            crate::quest_domain::ZONE_HEADMASTER_OFFICE
        );
        assert_eq!(
            return_route.zone_hops,
            vec!["travel_ravenwood_to_commons", "travel_commons_to_office"]
        );

        // 6. Complete final turn-in dialogue
        engine.finish_dialogue();
        assert!(engine.active_chain().unwrap().is_complete());
    }

    #[test]
    fn test_autonomous_engine_combat_and_exploration_objective_advancement() {
        let mut engine = setup_test_engine();
        engine.set_current_zone("Unicorn Way");

        // 1. Load canonical Unicorn Way starter combat chain
        let chain = unicorn_way_chain();
        let _ = engine
            .load_quest_chain(chain, None, 0.0)
            .expect("Unicorn Way chain should load");

        // Step 1: Talk to Private O'Ryan
        assert_eq!(
            engine.active_quest().unwrap().target_entity_or_landmark,
            "Private O'Ryan"
        );
        engine.finish_dialogue();

        // Step 2: Defeat 3 Lost Souls
        let step2 = engine.active_quest().unwrap();
        assert_eq!(step2.target_entity_or_landmark, "Lost Souls");
        assert_eq!(
            engine.objective_executor().unwrap().status(),
            ObjectiveStatus::InProgress {
                current: 0,
                required: 3
            }
        );

        let visual_combat = VisualReflexInput::new(true, false, true, Some(1.0), Some(1.0));
        let visual_roam = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let pose = Pose2D::new(120.0, 150.0, 0.0);

        // Encounter 1: Defeat 1 Lost Soul
        let _ = engine.step(
            10.0,
            visual_combat,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        let out1 = engine.step(
            50.0,
            visual_roam,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.objective_progress, Some((1, 3)));
        assert!(!out1.objective_satisfied);
        assert_eq!(
            engine.active_quest().unwrap().target_entity_or_landmark,
            "Lost Souls"
        );

        // Encounter 2: Defeat second Lost Soul
        let _ = engine.step(
            100.0,
            visual_combat,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        let out2 = engine.step(
            150.0,
            visual_roam,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out2.objective_progress, Some((2, 3)));
        assert!(!out2.objective_satisfied);

        // Encounter 3: Defeat third Lost Soul -> Satisfies objective and advances chain!
        let _ = engine.step(
            200.0,
            visual_combat,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        let out3 = engine.step(
            250.0,
            visual_roam,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out3.state, EngineState::FreeRoamNavigation);

        // Automatically advanced to Step 3: Talk to Private Stillson
        assert_eq!(
            engine.active_quest().unwrap().target_entity_or_landmark,
            "Private Stillson"
        );
        let route = engine
            .active_route()
            .expect("Route to Stillson should be planned");
        assert_eq!(route.target_anchor_name, "Private Stillson");

        // 2. Test Landmark Exploration Proximity Advancement
        let explore_fact = W101QuestFact::parse_from_text(
            "The Fireglobe",
            "Explore Fireglobe Theatre in Firecat Alley",
            true,
            None,
        )
        .expect("Valid explore fact");

        engine.clear_active_quest();
        engine.set_current_zone("Firecat Alley");
        let _ = engine
            .load_quest_route(&explore_fact, None, 300.0)
            .expect("Explore route should load");

        // Pose far from theatre
        let far_pose = Pose2D::new(0.0, 0.0, 0.0);
        let out_far = engine.step(
            350.0,
            visual_roam,
            Some(&far_pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(!out_far.objective_satisfied);

        // Pose near theatre (arrival within 50 units)
        let near_pose = Pose2D::new(640.0, -118.0, 10.0);
        let out_near = engine.step(
            400.0,
            visual_roam,
            Some(&near_pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(out_near.objective_satisfied);
    }

    #[test]
    fn test_engine_vitals_recovery_potion_and_refill_excursion() {
        let mut engine = setup_test_engine();
        engine.set_current_zone("The Commons");

        let quest = W101QuestFact::parse_from_text(
            "Enrollment",
            "Talk to Arthur Wethersfield in The Commons",
            true,
            None,
        )
        .expect("Valid quest fact");

        let pose = Pose2D::new(0.0, 0.0, 0.0);
        let _ = engine
            .load_quest_route(&quest, Some(&pose), 0.0)
            .expect("Route loaded");

        assert_eq!(engine.available_potions(), 2);
        assert!(!engine.vitals_recovery().is_recovering());

        // Step 1: Character suffers heavy damage (health_ratio: 0.15 < min_safe: 0.25)
        let low_health = VisualReflexInput::new(false, false, true, Some(0.15), Some(1.0));
        let out1 = engine.step(
            10.0,
            low_health,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );

        // Gated, drank potion, 1 potion remaining
        assert_eq!(out1.state, EngineState::VitalRecoveryGated);
        assert!(out1.is_vitals_recovering);
        assert_eq!(out1.available_potions, 1);
        assert_eq!(engine.vitals_recovery().potions_drunk(), 1);

        // Step 2: Health restores above threshold (health_ratio: 0.85)
        let healthy = VisualReflexInput::new(false, false, true, Some(0.85), Some(1.0));
        let out2 = engine.step(
            1500.0,
            healthy,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out2.state, EngineState::FreeRoamNavigation);
        assert!(!out2.is_vitals_recovering);

        // Step 3: Deplete remaining potion to 0 and take heavy damage again
        engine.set_available_potions(0);
        assert_eq!(engine.available_potions(), 0);

        let out3 = engine.step(
            2000.0,
            low_health,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out3.state, EngineState::VitalRecoveryGated);
        assert!(out3.is_vitals_recovering);
        // Engine should have diverted to Commons Potion Vendor
        let current_target = engine
            .active_route()
            .expect("Refill route active")
            .target_anchor_name
            .clone();
        assert!(
            current_target.contains("Vendor")
                || current_target.contains("Fountain")
                || current_target.contains("Potion"),
            "Expected vendor/fountain target, got: {}",
            current_target
        );

        // Step 4: Arrive at vendor coordinates (Commons Potion Vendor is at 120.0, -80.0)
        let vendor_pose = Pose2D::new(120.0, -80.0, 0.0);
        let out4 = engine.step(
            3000.0,
            low_health,
            Some(&vendor_pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out4.state, EngineState::VitalRecoveryGated);
        // Step 4.1: Interact key ('X') emitted for refill
        assert!(out4
            .events
            .iter()
            .any(|e| matches!(e, InputEvent::KeyDown { key_code: 0x58 })));

        // Step 5: Vitals restore after purchase, engine resumes original Artur Wethersfield quest route
        let out5 = engine.step(
            4000.0,
            healthy,
            Some(&vendor_pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out5.state, EngineState::FreeRoamNavigation);
        assert!(!out5.is_vitals_recovering);
        assert_eq!(engine.available_potions(), 2);
        assert_eq!(engine.vitals_recovery().refills_completed(), 1);
        assert_eq!(
            engine
                .active_route()
                .expect("Restored route")
                .target_anchor_name,
            "Artur Wethersfield"
        );
    }

    #[test]
    fn test_engine_fast_travel_teleport_actuation_and_zone_transition() {
        let mut engine = setup_test_engine();
        engine.set_current_zone(crate::quest_domain::ZONE_TRITON_AVENUE);

        let quest = W101QuestFact::parse_from_text(
            "Report to Merle",
            "Talk to Merle Ambrose in Headmaster's Office",
            true,
            None,
        )
        .expect("Valid quest fact");

        let pose = Pose2D::new(100.0, 100.0, 0.0);
        let route = engine
            .load_quest_route(&quest, Some(&pose), 0.0)
            .expect("Fast travel route planned");

        assert_eq!(route.zone_hops[0], "fast_travel_recall_to_commons");
        assert_eq!(
            engine.current_zone(),
            crate::quest_domain::ZONE_TRITON_AVENUE
        );

        // Step 1: Execute step -> detects pending fast travel and dispatches 'C' keypress
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out = engine.step(
            50.0,
            visual,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );

        assert_eq!(out.teleport_action, Some(TeleportType::RecallToCommons));
        assert!(out
            .events
            .iter()
            .any(|e| matches!(e, InputEvent::KeyDown { key_code: 0x43 })));
        assert_eq!(engine.current_zone(), crate::quest_domain::ZONE_COMMONS);
        assert_eq!(
            engine.active_route().unwrap().zone_hops,
            vec!["travel_commons_to_office"]
        );

        // Step 2: Test Mark Location at Merle Ambrose
        let ambrose_pose = Pose2D::new(0.0, 50.0, 0.0);
        let mark_events = engine
            .teleport_gatekeeper_mut()
            .mark_location(
                100.0,
                crate::quest_domain::ZONE_HEADMASTER_OFFICE,
                ambrose_pose,
                Some("Merle Ambrose".to_string()),
                Some(1.0),
            )
            .expect("Mark placed");

        assert_eq!(mark_events.len(), 3);
        assert_eq!(
            engine.active_mark_zone(),
            Some(crate::quest_domain::ZONE_HEADMASTER_OFFICE)
        );
    }

    #[test]
    fn test_engine_autonomous_deck_profile_switching() {
        let mut engine = setup_test_engine();
        assert_eq!(engine.active_deck_profile(), DeckProfileTag::MobAoE);

        // Load a Boss quest: should automatically switch to BossFeint profile
        let boss_quest = W101QuestFact::parse_from_text(
            "Golem Challenge",
            "Defeat Golem Tower in Golem Court",
            true,
            None,
        )
        .expect("Valid quest fact");

        let pose = Pose2D::new(0.0, 0.0, 0.0);
        let route = engine.load_quest_route(&boss_quest, Some(&pose), 0.0);
        assert!(route.is_ok(), "Expected valid route: {:?}", route.err());
        assert_eq!(engine.active_deck_profile(), DeckProfileTag::BossFeint);

        // Verify active profile candidate cards contain single-target damage spells
        let cards = engine
            .deck_manager()
            .active_profile()
            .unwrap()
            .to_candidate_cards();
        assert!(cards
            .iter()
            .any(|c| c.name.contains("Sunbird") || c.name.contains("Trap")));

        // Block switching during combat
        let blocked =
            engine
                .deck_manager_mut()
                .evaluate_and_switch(DeckProfileTag::MobAoE, true, true);
        assert_eq!(blocked, DeckSwapDecision::BlockedInCombat);
        assert_eq!(engine.active_deck_profile(), DeckProfileTag::BossFeint);

        // Load a mob quest: should switch back to MobAoE
        let mob_quest = W101QuestFact::parse_from_text(
            "Lost Souls Patrol",
            "Defeat 3 Lost Souls in Unicorn Way",
            true,
            None,
        )
        .expect("Valid quest fact");
        let route = engine.load_quest_route(&mob_quest, Some(&pose), 10.0);
        assert!(route.is_ok(), "Expected valid route: {:?}", route.err());
        assert_eq!(engine.active_deck_profile(), DeckProfileTag::MobAoE);
    }

    #[test]
    fn unread_vitals_hold_combat_turns_and_are_reported() {
        let pips = CombatPips::new(2, 0, 0);
        let player = sample_player();
        let enemies = sample_enemies();
        let hand = sample_cards();
        // Health unread, then mana unread: either one holds the turn, and a full-health `player`
        // supplied alongside does not count as a reading.
        for (health, mana) in [(None, Some(1.0)), (Some(1.0), None), (Some(1.0), Some(1.0))] {
            let mut engine = setup_test_engine();
            let visual = VisualReflexInput::new(true, false, true, health, mana);
            let mut decided = false;
            let mut last = None;
            for tick in 0..8 {
                let out = engine.step(
                    f64::from(tick) * 600.0,
                    visual,
                    None,
                    &[],
                    Some(&pips),
                    Some(&hand),
                    Some(&player),
                    Some(&enemies),
                    true,
                    false,
                    true,
                );
                decided |= out.combat_decision.is_some();
                last = Some(out);
            }
            let out = last.expect("ticked");
            let read = health.is_some() && mana.is_some();
            assert_eq!(decided, read, "health {health:?} mana {mana:?}");
            assert_eq!(out.engagement_held, !read);
            assert_eq!(out.vitals_unreadable_ms, (!read).then_some(4200.0));
        }
    }

    #[test]
    fn a_recent_reading_carries_a_duel_through_a_brief_loss() {
        let pips = CombatPips::new(2, 0, 0);
        let player = sample_player();
        let enemies = sample_enemies();
        let hand = sample_cards();
        let full = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let lost = VisualReflexInput::new(true, false, true, None, None);
        // Reads full at t=0, then enters a duel with both gauges unread from `lost_at`.
        let run = |lost_at: f64, focused_between: bool| {
            let mut engine = setup_test_engine();
            let mut tick = |now: f64, visual: VisualReflexInput, focused: bool| {
                engine.step(
                    now,
                    visual,
                    None,
                    &[],
                    Some(&pips),
                    Some(&hand),
                    Some(&player),
                    Some(&enemies),
                    focused,
                    false,
                    true,
                )
            };
            tick(0.0, full, true);
            if !focused_between {
                tick(100.0, full, false);
            }
            (0..8)
                .map(|i| tick(lost_at + f64::from(i) * 500.0, lost, true))
                .collect::<Vec<_>>()
        };
        let planned = |outs: &[EngineCycleOutput]| outs.iter().any(|o| o.combat_decision.is_some());

        let brief = run(500.0, true);
        assert!(planned(&brief));
        assert!(brief[0].vitals_estimated && !brief[0].engagement_held);
        assert_eq!(brief[0].health_ratio, None);
        assert!(brief.iter().all(|o| !matches!(
            &o.combat_decision,
            Some(CombatDecision::Pass { reason }) if reason == "emergency-flee"
        )));

        let stale = run(VITALS_CARRY_MS + 500.0, true);
        assert!(!planned(&stale) && stale[0].engagement_held);

        // Someone may have played while the window was unfocused.
        assert!(!planned(&run(500.0, false)));
    }

    #[test]
    fn unread_vitals_allow_roaming_and_talking_but_not_unclassified_interacts() {
        let pose = Pose2D::from_degrees(0.0, 0.0, 90.0);
        let step = |visual: VisualReflexInput| {
            let mut engine = setup_test_engine();
            engine.step(
                0.0,
                visual,
                Some(&pose),
                &[],
                None,
                None,
                None,
                None,
                true,
                false,
                true,
            )
        };
        let unread = VisualReflexInput::new(false, false, true, None, None);
        let pressed_x = |out: &EngineCycleOutput| {
            out.events
                .iter()
                .any(|e| matches!(e, InputEvent::KeyDown { key_code: 0x58 }))
        };

        let roaming = step(unread);
        assert_eq!(roaming.state, EngineState::FreeRoamNavigation);
        assert!(!roaming.engagement_held);
        assert_eq!(roaming.vitals_unreadable_ms, Some(0.0));

        let sigil = step(unread.with_prompt_text("Press X to Enter"));
        assert!(sigil.engagement_held && !pressed_x(&sigil));

        let talk = step(unread.with_prompt_text("Press X to Talk to Merle"));
        assert!(!talk.engagement_held && pressed_x(&talk));

        // With both gauges read the same sigil prompt is pressed.
        let read = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        assert!(pressed_x(&step(read.with_prompt_text("Press X to Enter"))));

        // A loading screen has no gauges and is not a reader fault.
        let loading = step(VisualReflexInput::new(false, true, true, None, None));
        assert_eq!(loading.vitals_unreadable_ms, None);
    }

    #[test]
    fn test_engine_treasure_card_quiver_integration() {
        let mut engine = setup_test_engine();
        assert_eq!(engine.sideboard_tc_count(), 11);

        // Enter combat with depressed health (10% health <= 35% threshold) and only damage spells
        let visual = VisualReflexInput::new(true, false, true, Some(0.10), Some(1.0));
        let pips = CombatPips::new(2, 0, 0);
        let mut player = sample_player();
        player.current_health = 50.0; // 10% health
        let enemies = sample_enemies();
        let hand = sample_cards(); // Firecat (damage only)

        let out = engine.step(
            100.0,
            visual,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            true,
            false,
            true,
        );

        assert_eq!(out.state, EngineState::TurnBasedCombat);
        assert_eq!(out.sideboard_tc_count, 11);
        assert_eq!(out.tc_demand, Some(TcCategory::EmergencyHeal));

        // Draw the emergency heal TC
        let drawn = engine
            .quiver_mut()
            .draw_card_for_demand(TcCategory::EmergencyHeal, 2);
        assert!(drawn.is_some());
        assert_eq!(drawn.unwrap().name, "Pixie");
        assert_eq!(engine.sideboard_tc_count(), 10);
    }

    #[test]
    fn test_engine_pet_will_cast_and_cantrip_integration() {
        let mut engine = setup_test_engine();
        assert_eq!(engine.pet_morale(), (100, 100));
        assert_eq!(engine.cantrip_energy(), (50, 50));

        // When entering combat where player plans attack, pet will-cast triggers buff stacking
        let visual = VisualReflexInput::new(true, false, true, Some(1.0), Some(1.0));
        let pips = CombatPips::new(2, 0, 0);
        let player = sample_player();
        let enemies = sample_enemies();
        let hand = sample_cards(); // Firecat

        // Step 1: Enters combat -> WaitingForTurn
        let _out1 = engine.step(
            0.0,
            visual,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            true,
            false,
            true,
        );

        // Step 2: Advances past turn stabilization delay (500ms) -> transitions to TurnReady
        let _out2 = engine.step(
            600.0,
            visual,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            true,
            false,
            true,
        );

        // Step 3: Turn ready -> Evaluates hand (Firecat) and triggers Pet Will-Cast (Fire Blade)
        let out = engine.step(
            650.0,
            visual,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            true,
            false,
            true,
        );

        assert_eq!(out.state, EngineState::TurnBasedCombat);
        assert!(out.pet_decision.is_some());
        match out.pet_decision.unwrap() {
            PetWillCastDecision::CastBuff {
                talent_name,
                buff_multiplier,
            } => {
                assert!(talent_name.contains("Blade"));
                assert!((buff_multiplier - 0.35).abs() < 1e-4);
            }
            other => panic!("Expected CastBuff, got {:?}", other),
        }
        assert_eq!(engine.pet_morale(), (90, 100)); // 10 morale consumed

        // Evaluate solo chest cantrip unlock
        let player_pos = (100.0, 100.0, 0.0);
        let chest_pos = (120.0, 120.0, 0.0);
        let cantrip_dec = engine.pet_arbiter_mut().evaluate_chest_cantrip(
            player_pos,
            chest_pos,
            &CantripChestType::Solo,
            1,
            200.0,
        );
        assert!(matches!(
            cantrip_dec,
            CantripDispatchDecision::UnlockChest { .. }
        ));
        assert_eq!(engine.cantrip_energy(), (45, 50)); // 5 energy consumed
    }

    #[test]
    fn withdrawn_providers_are_not_stepped() {
        type Start = fn(&mut AutonomousGameEngine);
        let cases: [(&str, &str, bool, Start); 6] = [
            (
                crate::combat_session_orchestrator::REGISTRY.module,
                "w101.combat.turn-execution",
                true,
                |_| {},
            ),
            (
                crate::silver_chest_orchestrator::REGISTRY.module,
                "w101.minigame.silver-chest",
                false,
                |e| e.start_silver_chest(None, 0.0).expect("starts"),
            ),
            (
                crate::bazaar_and_crafting_orchestrator::REGISTRY.module,
                "w101.economy.craft-and-trade",
                false,
                |e| {
                    let recipe = starter_novice_dagger();
                    let station = recipe.station_required;
                    e.start_crafting(recipe, station);
                },
            ),
            (
                crate::gardening_session_orchestrator::REGISTRY.module,
                "w101.gardening.session",
                false,
                |e| e.start_gardening(),
            ),
            (
                crate::castle_housing_and_plot_engine::REGISTRY.module,
                "w101.housing.planting",
                false,
                |e| e.start_housing_plot(None),
            ),
            (
                crate::castle_magic_and_estate_orchestrator::REGISTRY.module,
                "w101.housing.castle-magic",
                false,
                |e| e.start_castle_magic(),
            ),
        ];
        for (module, capability, in_combat, start) in cases {
            let mut engine = setup_test_engine();
            let mut withdrawn = crate::module_registries::registry();
            assert!(withdrawn.unregister(module));
            engine.adopt_capabilities(&withdrawn);
            start(&mut engine);
            let visual = VisualReflexInput::new(in_combat, false, true, Some(1.0), Some(1.0));
            let out = engine.step(
                50.0,
                visual,
                None,
                &[],
                None,
                None,
                None,
                None,
                true,
                false,
                true,
            );
            assert_eq!(
                engine.refused_call(),
                Some(CallError::Unprovided(capability)),
                "{capability} in {:?}",
                out.state
            );
            // Releases of keys another mode held are expected; nothing may be pressed or moved.
            assert!(
                out.events
                    .iter()
                    .all(|e| matches!(e, InputEvent::KeyUp { .. } | InputEvent::MouseUp { .. })),
                "{capability}: {:?}",
                out.events
            );
        }
    }

    #[test]
    fn withdrawn_fishing_provider_is_not_stepped() {
        let mut engine = setup_test_engine();
        let mut withdrawn = crate::module_registries::registry();
        assert!(withdrawn.unregister(crate::fishing_session_orchestrator::REGISTRY.module));
        engine.adopt_capabilities(&withdrawn);
        engine.start_fishing(0.0);
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out = engine.step(
            50.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out.fishing_phase, None);
        assert_eq!(engine.fishing_phase(), FishingSessionPhase::Inactive);
        assert_eq!(
            engine.refused_call(),
            Some(CallError::Unprovided("w101.fishing.session"))
        );
    }

    #[test]
    fn test_engine_fishing_orchestration_lifecycle() {
        let mut engine = setup_test_engine();
        assert_eq!(engine.fishing_phase(), FishingSessionPhase::Inactive);

        // Start fishing
        engine.start_fishing(0.0);
        assert_eq!(engine.fishing_phase(), FishingSessionPhase::SelectingLure);
        assert_eq!(engine.state(), EngineState::AcousticFishing);

        // Step 1: Arm lure (cancels navigation keys, sends hotbar '1')
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out1 = engine.step(
            50.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::AcousticFishing);
        assert_eq!(
            out1.fishing_phase,
            Some(FishingSessionPhase::AimingAndCasting)
        );
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x31 }));
        assert!(out1.events.contains(&InputEvent::KeyUp { key_code: 0x31 }));

        // Stop fishing safely
        let stop_events = engine.stop_fishing();
        assert_eq!(engine.fishing_phase(), FishingSessionPhase::Inactive);
        assert_eq!(engine.state(), EngineState::FreeRoamNavigation);
        assert!(stop_events.is_empty());
    }

    #[test]
    fn test_engine_pet_training_lifecycle() {
        let mut engine = setup_test_engine();
        assert_eq!(engine.pet_training_phase(), PetTrainingPhase::Inactive);

        // Start pet training with 10 energy at time 0.0
        engine.start_pet_training(10, 0.0);
        assert_eq!(engine.pet_training_phase(), PetTrainingPhase::EnteringKiosk);
        assert_eq!(engine.state(), EngineState::PetPavilionTraining);

        // Step 1: Entering kiosk sends 'X' key press
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out1 = engine.step(
            50.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::PetPavilionTraining);
        assert_eq!(
            out1.pet_training_phase,
            Some(PetTrainingPhase::EnteringKiosk)
        );
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));

        // Stop pet training safely
        let stop_events = engine.stop_pet_training();
        assert_eq!(engine.pet_training_phase(), PetTrainingPhase::Inactive);
        assert_eq!(engine.state(), EngineState::FreeRoamNavigation);
        assert!(stop_events.is_empty());
    }

    #[test]
    fn test_engine_silver_chest_lifecycle() {
        let mut engine = setup_test_engine();
        assert_eq!(*engine.silver_chest_phase(), SilverChestPhase::Inactive);

        // Start silver chest puzzle solving
        engine
            .start_silver_chest(Some(SilverChestPuzzleType::ShockALock), 0.0)
            .expect("Silver chest start should succeed");
        assert_eq!(
            *engine.silver_chest_phase(),
            SilverChestPhase::InteractingWithChest
        );
        assert_eq!(engine.state(), EngineState::SilverChestPuzzle);

        // Step 1: Emits interact key 'X' (0x58)
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out1 = engine.step(
            150.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::SilverChestPuzzle);
        assert_eq!(
            out1.silver_chest_phase,
            Some(SilverChestPhase::InteractingWithChest)
        );
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));

        // Stop silver chest safely
        let stop_events = engine.stop_silver_chest();
        assert_eq!(*engine.silver_chest_phase(), SilverChestPhase::Inactive);
        assert_eq!(engine.state(), EngineState::FreeRoamNavigation);
        assert!(stop_events.is_empty());
    }

    #[test]
    fn test_engine_reagent_harvest_and_crown_shop_exclusion() {
        let mut engine = setup_test_engine();

        // 1. Reagent harvest prompt
        let visual_reagent = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_prompt_text("Press X to Collect Red Mandrake");
        let out1 = engine.step(
            100.0,
            visual_reagent,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(engine.total_reagents_harvested(), 1);
        assert!(matches!(
            out1.world_interact,
            Some(WorldInteractKind::ReagentHarvest { .. })
        ));
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));

        // 2. Crown Shop purchase prompt: MUST BE HARD BLOCKED and dispatch VK_ESCAPE
        let visual_crowns = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_prompt_text("Buy with Crowns (500 Crowns)");
        let out2 = engine.step(
            500.0,
            visual_crowns,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(out2.crown_purchase_blocked);
        assert_eq!(engine.total_crown_purchases_blocked(), 1);
        assert!(out2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x1B })); // VK_ESCAPE
        assert!(!out2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));
    }

    #[test]
    fn test_engine_crafting_lifecycle_and_crown_exclusion() {
        let mut engine = setup_test_engine();
        let ring = starter_novice_ring();

        // 1. Add reagents to orchestrator
        engine
            .bazaar_crafting_orchestrator_mut()
            .add_reagents("Cat Tail", 4);
        engine
            .bazaar_crafting_orchestrator_mut()
            .add_reagents("Stone Block", 8);

        // 2. Start crafting session
        engine.start_crafting(ring.clone(), CraftingStationKind::Basic);
        assert_eq!(engine.state(), EngineState::BazaarAndCrafting);

        // 3. Step execution: synthesize item
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out1 = engine.step(
            100.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::BazaarAndCrafting);
        assert_eq!(
            out1.bazaar_crafting_phase,
            Some(BazaarAndCraftingPhase::AtCraftingStation)
        );
        assert_eq!(engine.total_items_crafted(), 1);
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x0D }));

        // 4. Crown speedup prompt encountered: MUST BE HARD BLOCKED
        let visual_speedup = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_prompt_text("Speed up cooldown with 50 Crowns");
        let out2 = engine.step(
            500.0,
            visual_speedup,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(out2.crown_purchase_blocked);
        assert_eq!(engine.total_crown_speedups_blocked(), 1);
        assert!(out2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x1B })); // VK_ESCAPE

        // 5. Stop crafting
        engine.stop_crafting();
        assert_eq!(engine.state(), EngineState::FreeRoamNavigation);
    }

    #[test]
    fn test_engine_gardening_lifecycle_and_crown_exclusion() {
        let mut engine = setup_test_engine();

        // 1. Add Elder plant and thirsty plant to gardening orchestrator
        let mut elder = GardenPlant::new(10, "Couch Potatoes", (0.0, 0.0, 0.0));
        elder.stage = PlantGrowthStage::Elder;
        engine.gardening_orchestrator_mut().upsert_plant(elder);

        let mut thirsty = GardenPlant::new(11, "Evil Magma Peas", (5.0, 0.0, 0.0));
        thirsty.add_need(PlantNeed::Water);
        engine.gardening_orchestrator_mut().upsert_plant(thirsty);

        // 2. Start gardening maintenance
        engine.start_gardening();
        assert_eq!(engine.state(), EngineState::GardeningMaintenance);

        // 3. Step 1: Elder harvest should execute first (0 energy)
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out1 = engine.step(
            100.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::GardeningMaintenance);
        assert_eq!(
            out1.gardening_phase,
            Some(GardeningSessionPhase::HarvestingCrops)
        );
        assert_eq!(engine.total_elder_harvests(), 1);
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 })); // VK_X

        // 4. Step 2: Satisfy water need (at 500ms > debounce)
        let out2 = engine.step(
            500.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(
            out2.gardening_phase,
            Some(GardeningSessionPhase::SatisfyingNeeds)
        );
        assert_eq!(engine.total_needs_satisfied(), 1);
        assert!(out2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x20 })); // VK_SPACE

        // 5. Crown Energy Elixir prompt encountered: MUST BE HARD BLOCKED
        let visual_elixir = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_prompt_text("Buy Energy Elixir (250 Crowns)");
        let out3 = engine.step(
            900.0,
            visual_elixir,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(out3.crown_purchase_blocked);
        assert!(out3
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x1B })); // VK_ESCAPE

        // 6. Stop gardening
        engine.stop_gardening();
        assert_eq!(engine.state(), EngineState::FreeRoamNavigation);
    }

    #[test]
    fn test_engine_housing_plot_lifecycle_and_crown_exclusion() {
        let mut engine = setup_test_engine();
        let cp_spec = seed_couch_potatoes();

        // 1. Create 1 tilled plot so centroid exists and likes can be placed
        engine.housing_engine_mut().upsert_plot(GardenPlot::new(
            1,
            PlotSize::Medium,
            false,
            (0.0, 0.0, 0.0),
        ));

        // 2. Start housing plot session with Couch Potatoes
        engine.start_housing_plot(Some(cp_spec));
        assert_eq!(engine.state(), EngineState::CastleHousingPlot);

        // 3. Step 1: Missing "Like" placement (Tropical Garden Gnome, etc.)
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out1 = engine.step(
            100.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::CastleHousingPlot);
        assert_eq!(out1.housing_phase, Some(HousingSessionPhase::PlacingLikes));
        assert_eq!(engine.total_likes_placed(), 1);
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x20 })); // VK_SPACE

        // 4. Now add a pending grid position to till
        engine
            .housing_engine_mut()
            .add_pending_position((5.0, 5.0, 0.0));

        // 5. Step 2: Till un-tilled plot (at 600ms > debounce)
        let out2 = engine.step(
            600.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out2.housing_phase, Some(HousingSessionPhase::TillingPlots));
        assert_eq!(engine.total_plots_tilled(), 1);
        assert!(out2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x20 })); // VK_SPACE

        // 6. Crown housing purchase prompt encountered: MUST BE HARD BLOCKED
        let visual_crown = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_prompt_text("Unlock Additional Housing Slots for 500 Crowns");
        let out3 = engine.step(
            1200.0,
            visual_crown,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(out3.crown_purchase_blocked);
        assert!(out3
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x1B })); // VK_ESCAPE

        // 7. Stop housing plot session
        engine.stop_housing_plot();
        assert_eq!(engine.state(), EngineState::FreeRoamNavigation);
    }

    #[test]
    fn test_engine_castle_magic_lifecycle_and_crown_exclusion() {
        let mut engine = setup_test_engine();

        // 1. Register a tapestry
        let tapestry = TapestryTeleport::new(
            200,
            "Tapestry to Caliburn",
            "Caliburn",
            "Avalon",
            (0.0, 0.0, 0.0),
        );
        engine
            .castle_magic_orchestrator_mut()
            .add_tapestry(tapestry);

        // 2. Start Castle Magic session
        engine.start_castle_magic();
        assert_eq!(engine.state(), EngineState::CastleMagicEstate);
        assert_eq!(
            engine.castle_magic_phase(),
            CastleMagicPhase::IdleMonitoring
        );

        // 3. Initiate tapestry teleport
        assert!(engine
            .castle_magic_orchestrator_mut()
            .start_tapestry_teleport(200, 100.0)
            .is_ok());

        // 4. Step 1: Tapestry interact pulse ('X')
        let visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out1 = engine.step(
            100.0,
            visual,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert_eq!(out1.state, EngineState::CastleMagicEstate);
        assert_eq!(
            out1.castle_magic_phase,
            Some(CastleMagicPhase::AwaitingEstateZoneTransition)
        );
        assert_eq!(engine.total_tapestry_teleports(), 1);
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 })); // VK_X

        // 5. Crown Castle Magic purchase prompt encountered: MUST BE HARD BLOCKED
        let visual_crown = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_prompt_text("Buy Castle Magic Spells for 500 Crowns");
        let out2 = engine.step(
            500.0,
            visual_crown,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(out2.crown_purchase_blocked);
        assert!(out2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x1B })); // VK_ESCAPE

        // 6. Confirm estate transition
        engine
            .castle_magic_orchestrator_mut()
            .confirm_zone_transition(EstateZone::CustomEstate("Caliburn".into()));
        assert_eq!(
            engine.castle_magic_orchestrator().current_estate_zone(),
            &EstateZone::CustomEstate("Caliburn".into())
        );

        // 7. Stop Castle Magic
        engine.stop_castle_magic();
        assert_eq!(engine.state(), EngineState::FreeRoamNavigation);
    }

    #[test]
    fn test_engine_composable_subsystem_registry_and_safety_veto() {
        let mut engine = setup_test_engine();

        // Register a CastleMagicAndEstateOrchestrator via the composable DomainSubsystem trait
        let mut magic = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
        magic.add_tapestry(TapestryTeleport::new(
            77,
            "Tapestry to Wysteria",
            "Pigswick Academy",
            "Wysteria",
            (0.0, 0.0, 0.0),
        ));
        magic.start();
        let _ = magic.start_tapestry_teleport(77, 100.0);

        engine.register_subsystem(Box::new(magic));
        assert_eq!(engine.subsystem_telemetry().len(), 1);

        // 1. Crown prompt is globally intercepted by SafetyVetoFilter BEFORE subsystem executes
        let visual_crown = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_prompt_text("Buy Housing Elixir (250 Crowns)");
        let out1 = engine.step(
            100.0,
            visual_crown,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(out1.crown_purchase_blocked);
        assert_eq!(engine.safety_veto().stats().total_crown_vetoes, 1);
        assert!(out1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x1B }));

        // 2. Normal tick dispatches through the registered DomainSubsystem
        let visual_normal = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let out2 = engine.step(
            200.0,
            visual_normal,
            None,
            &[],
            None,
            None,
            None,
            None,
            true,
            false,
            true,
        );
        assert!(out2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 })); // VK_X
        assert_eq!(engine.subsystem_telemetry()[0].actions_completed, 1);
    }
}
