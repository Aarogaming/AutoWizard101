//! `maelstrom-w101`: Wizard101-specific domain modules (quest, fishing, minigame, combat
//! evaluation, deck encoding, combat geometry, audio cues, and the canonical behavior tree)
//! built on `maelstrom-core`'s generic, game-neutral engines. Generic engines (GOAP,
//! behavior tree primitives, costmap, kinematics, spatial index, predictive rollout,
//! ontology, capability tokens, mission) stay in `maelstrom-core`; this crate holds only the
//! Wizard101 knowledge and wiring on top of them (the G8 core/domain split).

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod audio_cue;
pub mod autonomous_game_engine;
pub mod bazaar_and_crafting_orchestrator;
#[path = "../../../MaelstromNavigation/rust/w101_behavior_tree.rs"]
pub mod behavior_tree_w101;
/// Stutter-free alias for [`behavior_tree_w101`].
pub use behavior_tree_w101 as behavior_tree;
pub mod castle_housing_and_plot_engine;
pub mod castle_magic_and_estate_orchestrator;
pub mod catalog_provenance;
pub mod combat_coach;
pub mod combat_deck_builder;
pub mod combat_farming_loop;
pub mod combat_geometry;
pub mod combat_knowledge_pack;
pub mod combat_session_orchestrator;
pub mod combat_turn_evaluator;
pub mod daily_circuit_orchestrator;
#[cfg(feature = "deck_codec")]
pub mod deck_encoder;
pub mod deck_profile_manager;
pub mod demonstration_pack_distiller;
pub mod domain_subsystem;
pub mod dungeon_instance_conductor;
pub mod encounter_reactions;
pub mod fetch_quest_planner;
pub mod fishing_domain;
pub mod fishing_session_orchestrator;
pub mod garden_circle_builder;
pub mod gardening_session_orchestrator;
pub mod intent_decomposer;
pub mod interaction_policy;
pub mod inventory_manager;
pub mod ladder_interlock_engine;
pub mod layout_candidate;
pub mod macro_pipeline;
pub mod memory_decoders;
pub mod minigame_and_fishing_bridge;
pub mod minigame_domain;
pub mod module_registries;
pub mod navigation_conductor;
#[path = "../../../MaelstromNavigation/rust/w101_navigation_session_orchestrator.rs"]
pub mod navigation_session_orchestrator;
pub mod normalized_combat_layout;
pub mod pet_and_cantrip_arbiter;
pub mod pet_pavilion_orchestrator;
pub mod pet_talent_calculator;
pub mod player_mimicry_card_synthesizer;
pub mod potion_motion_board;
pub mod progression_supervisor;
pub mod quest_combat_autopilot;
pub mod quest_domain;
pub mod quest_intent;
pub mod quest_interpreter;
pub mod quest_objective_executor;
#[path = "../../../MaelstromNavigation/rust/w101_quest_route_synthesizer.rs"]
pub mod quest_route_synthesizer;
pub mod reagent_and_loot_collector;
pub mod side_activity_conductor;
pub mod silver_chest_orchestrator;
pub mod spellbook_controller_schema;
pub mod teleport_gatekeeper;
pub mod treasure_card_quiver;
pub mod vitals_recovery_manager;
pub mod w101_game_pack;
pub mod w101_timer_monitor;
pub mod world_topology_pack;

pub use autonomous_game_engine::{
    AutonomousEngineConfig, AutonomousGameEngine, EngineCycleOutput, EngineState, VisualReflexInput,
};
pub use bazaar_and_crafting_orchestrator::{
    starter_novice_dagger, starter_novice_ring, transmute_black_pearl, transmute_diamond,
    BazaarAndCraftingConfig, BazaarAndCraftingOrchestrator, BazaarAndCraftingPhase,
    BazaarCraftingStats, BazaarCraftingStepReceipt, BazaarPolicy, BazaarTransaction, CrafterRank,
    CraftingRecipe, CraftingSlot, CraftingStationKind, CraftingSynthesisDecision, RecipeIngredient,
};
pub use castle_housing_and_plot_engine::{
    seed_couch_potatoes, seed_evil_magma_peas, seed_king_parsley, CastleHousingAndPlotEngine,
    CastleHousingConfig, CastleHousingStats, GardenPlot, HousingActionProposal, HousingCategory,
    HousingItem, HousingSessionPhase, HousingStepReceipt, PlotSize, SeedSpecification,
};
pub use castle_magic_and_estate_orchestrator::{
    CastleMagicAndEstateOrchestrator, CastleMagicConfig, CastleMagicPhase, CastleMagicStats,
    CastleMagicStepReceipt, EstateZone, MagicActionKind, MagicItemEntity, MagicTriggerType,
    TapestryTeleport,
};
pub use combat_session_orchestrator::{
    CombatOrchestratorConfig, CombatOrchestratorStep, CombatSessionOrchestrator,
    CombatSessionPhase, RoundActionReceipt,
};
pub use combat_turn_evaluator::{
    CombatCardCandidate, CombatDecision, CombatPips, CombatTurnEvaluator, CombatantState,
    MagicSchool,
};
pub use daily_circuit_orchestrator::{
    DailyCircuitAction, DailyCircuitOrchestrator, DailyCircuitPlan, DailyCircuitPolicy,
    DailyCircuitRequest, DailyCircuitStep, WizardDailyProfile,
};
pub use deck_profile_manager::{
    starter_boss_feint_profile, starter_mob_aoe_profile, starter_school_prism_profile,
    DeckCardEntry, DeckProfile, DeckProfileConfig, DeckProfileManager, DeckSwapDecision,
};
pub use domain_subsystem::{
    CompositeDomainSubsystem, DomainSubsystem, PerceptionContext, SubsystemPriority,
    SubsystemRegistry, SubsystemStepResult, SubsystemTelemetry,
};
pub use fishing_domain::{
    CaughtFish, FishEntity, FishSchool, FishingOutcome, FishingProposal, FishingSessionStats,
    FishingSpell, FishingSpellKind, FishingState, FishingStateMachine, LureRank, PondSurface,
    Vector3D,
};
pub use fishing_session_orchestrator::{
    FishingOrchestratorConfig, FishingOrchestratorStep, FishingSessionOrchestrator,
    FishingSessionPhase, FishingStepReceipt,
};
pub use gardening_session_orchestrator::{
    GardenPlant, GardeningActionProposal, GardeningConfig, GardeningPolicy,
    GardeningSessionOrchestrator, GardeningSessionPhase, GardeningSpell, GardeningStats,
    GardeningStepReceipt, PestRank, PlantGrowthStage, PlantNeed,
};
pub use interaction_policy::{
    AdapterToolClass, InteractionPolicyError, W101InteractionPolicy, CLIENT_INTERNAL_TOOLS,
    OFFLINE_ADAPTER_TOOLS, PROCESS_OBSERVATION_TOOLS, REASON_CLIENT_INTERNAL_BLOCKED,
    REASON_PROCESS_OBSERVATION_DISABLED, REASON_UNREVIEWED_TOOL_BLOCKED,
};
pub use ladder_interlock_engine::{
    InterlockDecision, LadderInterlockEngine, TagDatabase, TagKind, TAG_CMD_EVASIVE_RETREAT,
    TAG_CMD_FLEE, TAG_CMD_HEAL_POTION, TAG_CMD_PAUSE, TAG_COMBAT_PIPS, TAG_COMBAT_ROUND,
    TAG_NAV_ARRIVED, TAG_NAV_HAZARD_COUNT, TAG_SYS_HEALTH_KNOWN, TAG_SYS_HEALTH_PCT,
    TAG_SYS_INTERACT_PROMPT, TAG_SYS_IN_COMBAT, TAG_SYS_IN_DIALOGUE, TAG_SYS_IS_FOCUSED,
    TAG_SYS_IS_LOADING, TAG_SYS_MANA_KNOWN, TAG_SYS_MANA_PCT,
};
pub use macro_pipeline::{
    macro_to_graph, simplify_path_rdp, MacroCompiler, MacroExecutor, MacroGraph, MacroNode,
    MacroNodePayload, MacroRecorder, MacroTickAction, MacroWaypoint, PairedDemonstrationStep,
    RawInputEvent, TelemetrySnapshot, TriggerTelemetry, MACRO_GRAPH_SCHEMA,
};
pub use maelstrom_core::goap::DeckProfileTag;
pub use navigation_session_orchestrator::{
    MobHazard, NavigationOrchestratorConfig, NavigationPhase, NavigationSessionOrchestrator,
    NavigationStepResult,
};
pub use normalized_combat_layout::{CombatActuator, NormalizedCombatLayout};
pub use pet_and_cantrip_arbiter::{
    CantripArbiterConfig, CantripCategory, CantripChestType, CantripDispatchDecision,
    CantripEnergyPool, CantripSpell, PetAndCantripArbiter, PetCombatState, PetWillCastDecision,
    PetWillCastTalent,
};
pub use pet_pavilion_orchestrator::{
    DanceArrow, PetPavilionConfig, PetPavilionOrchestrator, PetSnack, PetStatType,
    PetTrainingOrchestratorStep, PetTrainingPhase, PetTrainingStepReceipt, SnackAffinity,
    SnackFeedingPolicy,
};
pub use potion_motion_board::{
    NonWrappingSlideFill, PotionMotionBoard, PotionMotionBoardError, PotionMotionMove,
    PotionMotionMoveAxis, PotionMotionProposal, DEFAULT_MIN_MATCH_SIZE, MAX_BOARD_DIMENSION,
    UNKNOWN_CELL_TOKENS,
};
pub use quest_combat_autopilot::{
    AutopilotDecision, AutopilotOrchestrator, AutopilotPolicy, AutopilotStateSnapshot,
    AutopilotTickAction, AutopilotTickRequest, NearbyCantripChest, NearbyWorldCollectible,
};
pub use quest_interpreter::{
    DialogueState, DialogueStateMachine, QuestAcceptPolicy, QuestArchetype, W101QuestFact,
};
pub use quest_objective_executor::{MobEngagementPolicy, ObjectiveStatus, QuestObjectiveExecutor};
pub use quest_route_synthesizer::{
    enrollment_chain, good_impression_chain, lore_of_magic_chain, unicorn_way_chain, QuestChain,
    QuestRoute, QuestRouteSynthesizer,
};
pub use reagent_and_loot_collector::{
    classify_reagent, parse_interact_prompt, PurchaseGuardDecision, ReagentAndLootCollector,
    ReagentCollectorConfig, ReagentCollectorStats, ReagentRarity, WorldInteractKind,
};
pub use silver_chest_orchestrator::{
    ShockALockState, ShockALockTile, ShockALockTileType, SilverChestConfig,
    SilverChestOrchestrator, SilverChestPhase, SilverChestStepReceipt,
};
pub use spellbook_controller_schema::{
    CardFace, CardRuneToken, CardSchool, CompareOp, LadderCoil, LadderContact, LadderRung,
    PageSide, RungEvaluationResult, SpellbookCard, SpellbookFolio, SpellbookFolioLayout,
    SpellbookHitTarget, SpellbookTab,
};
pub use teleport_gatekeeper::{
    MarkedLocation, TeleportConfig, TeleportDecision, TeleportGatekeeper, TeleportRejectionReason,
    TeleportType,
};
pub use treasure_card_quiver::{
    DiscardSelector, SideboardQuiver, TcCategory, TcDemandReason, TcDrawDemand, TcDrawEvaluator,
    TcDrawPlan, TcDrawPolicyConfig, TreasureCard,
};
pub use vitals_recovery_manager::{
    RecoveryCycleAction, RecoveryState, VitalsRecoveryConfig, VitalsRecoveryManager,
};
pub use w101_game_pack::{DiegoCue, W101GamePack, W101PackMode, W101PackRunner};
pub use w101_timer_monitor::{W101TimerAndRegenMonitor, W101TimerConfig, W101TimerSnapshot};

/// Stutter-free module aliases for callers migrating off `w101_*` / `*_engine` names.
pub use domain_subsystem as subsystem;
pub use ladder_interlock_engine as interlock;
pub use w101_game_pack as game_pack;
pub use w101_timer_monitor as timer_monitor;
