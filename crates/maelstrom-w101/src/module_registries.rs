//! `module_registries`: the stack of Wizard101 module registries the data service loads.
//!
//! Each entry lives in its own module; this list only collects them. The accountability test in
//! `maelstrom-core` fails if a module has a registry that is missing here.

use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};

/// A registry holding the stack, for callers no host has handed one to.
pub fn registry() -> MasterRegistry {
    let mut registry = MasterRegistry::default();
    // A refused stack leaves the registry empty, so every call through it is refused.
    let _ = registry.register(STACK);
    registry
}

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.registry.stack",
        inputs: &[],
        outputs: &["module-registries"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["data.registry"],
};

/// Every Wizard101 module registry.
pub const STACK: &[&ModuleRegistry] = &[
    &REGISTRY,
    &crate::autonomous_game_engine::REGISTRY,
    &crate::bazaar_and_crafting_orchestrator::REGISTRY,
    &crate::castle_housing_and_plot_engine::REGISTRY,
    &crate::castle_magic_and_estate_orchestrator::REGISTRY,
    &crate::combat_farming_loop::REGISTRY,
    &crate::combat_session_orchestrator::REGISTRY,
    &crate::combat_turn_evaluator::REGISTRY,
    &crate::domain_subsystem::REGISTRY,
    &crate::fishing_session_orchestrator::REGISTRY,
    &crate::gardening_session_orchestrator::REGISTRY,
    &crate::silver_chest_orchestrator::REGISTRY,
    &crate::audio_cue::REGISTRY,
    &crate::catalog_provenance::REGISTRY,
    &crate::combat_coach::REGISTRY,
    &crate::combat_coach::enchantment::REGISTRY,
    &crate::combat_coach::profile::REGISTRY,
    &crate::combat_deck_builder::REGISTRY,
    &crate::combat_geometry::REGISTRY,
    &crate::combat_knowledge_pack::REGISTRY,
    &crate::daily_circuit_orchestrator::REGISTRY,
    #[cfg(feature = "deck_codec")]
    &crate::deck_encoder::REGISTRY,
    &crate::deck_profile_manager::REGISTRY,
    &crate::demonstration_pack_distiller::REGISTRY,
    &crate::dungeon_instance_conductor::REGISTRY,
    &crate::encounter_reactions::REGISTRY,
    &crate::fetch_quest_planner::REGISTRY,
    &crate::fishing_domain::REGISTRY,
    &crate::garden_circle_builder::REGISTRY,
    &crate::intent_decomposer::REGISTRY,
    &crate::interaction_policy::REGISTRY,
    &crate::inventory_manager::REGISTRY,
    &crate::ladder_interlock_engine::REGISTRY,
    &crate::layout_candidate::REGISTRY,
    &crate::macro_pipeline::REGISTRY,
    &crate::minigame_and_fishing_bridge::REGISTRY,
    &crate::minigame_domain::REGISTRY,
    &crate::normalized_combat_layout::REGISTRY,
    &crate::pet_and_cantrip_arbiter::REGISTRY,
    &crate::pet_talent_calculator::REGISTRY,
    &crate::player_mimicry_card_synthesizer::REGISTRY,
    &crate::potion_motion_board::REGISTRY,
    &crate::progression_supervisor::REGISTRY,
    &crate::quest_combat_autopilot::REGISTRY,
    &crate::quest_domain::REGISTRY,
    &crate::quest_intent::REGISTRY,
    &crate::quest_interpreter::REGISTRY,
    &crate::quest_objective_executor::REGISTRY,
    &crate::reagent_and_loot_collector::REGISTRY,
    &crate::side_activity_conductor::REGISTRY,
    &crate::spellbook_controller_schema::REGISTRY,
    &crate::teleport_gatekeeper::REGISTRY,
    &crate::treasure_card_quiver::REGISTRY,
    &crate::vitals_recovery_manager::REGISTRY,
    &crate::w101_timer_monitor::REGISTRY,
    &crate::world_topology_pack::REGISTRY,
    &crate::w101_game_pack::REGISTRY,
    &crate::memory_decoders::REGISTRY,
    &crate::navigation_conductor::REGISTRY,
    &crate::pet_pavilion_orchestrator::REGISTRY,
];
