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
    &crate::w101_game_pack::REGISTRY,
];
