//! `module_registries`: the stack of core module registries the data service loads.
//!
//! Each entry lives in its own module; this list only collects them.

use crate::data_service::{CallSpec, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.registry.stack",
        inputs: &[],
        outputs: &["module-registries"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["data.registry"],
};

/// Every declared core module registry.
pub const STACK: &[&ModuleRegistry] = &[
    &REGISTRY,
    &crate::ach_diagnosis::REGISTRY,
    #[cfg(feature = "std")]
    &crate::binary_bus::REGISTRY,
    &crate::capability_token::REGISTRY,
    &crate::card_instance_tracker::REGISTRY,
    &crate::card_stack::REGISTRY,
    &crate::causal_dag::REGISTRY,
    &crate::classic_ml::REGISTRY,
    &crate::combat_round::REGISTRY,
    &crate::conformal_drift::REGISTRY,
    &crate::data_hub::REGISTRY,
    &crate::data_service::REGISTRY,
    &crate::decision_record::REGISTRY,
    &crate::delta_vision::REGISTRY,
    &crate::differential_lineage::REGISTRY,
    &crate::game_card::REGISTRY,
    &crate::goap::REGISTRY,
    &crate::hypothesis_ledger::REGISTRY,
    &crate::intelligence_ladder::REGISTRY,
    #[cfg(feature = "std")]
    &crate::ipc_bus::REGISTRY,
    &crate::ladder_logic::REGISTRY,
    &crate::mission::REGISTRY,
    &crate::mpck_si_bridge::REGISTRY,
    &crate::multi_radix_frame::REGISTRY,
    &crate::negative_contracts::REGISTRY,
    &crate::onboard_packet::REGISTRY,
    &crate::ontology::REGISTRY,
    &crate::operation_envelope::REGISTRY,
    #[cfg(feature = "std")]
    &crate::pack_store::REGISTRY,
    &crate::permission_floor::REGISTRY,
    &crate::plc_watchdog_supervisor::REGISTRY,
    &crate::predictive_rollout::REGISTRY,
    &crate::primitives::REGISTRY,
    &crate::recording_env::REGISTRY,
    &crate::replay_scorecard::REGISTRY,
    &crate::rubric_frame::REGISTRY,
    &crate::scan_machine::REGISTRY,
    &crate::skeleton_autofill::REGISTRY,
    &crate::tag_db::REGISTRY,
    &crate::ternary_hdc::REGISTRY,
    &crate::trajectory_streamer::REGISTRY,
    &crate::ui_transaction::REGISTRY,
    &crate::virtual_patch::REGISTRY,
];
