//! `module_registries`: the stack of platform, reflex and fallback module registries the data service loads.
//!
//! Each entry lives in its own module; this list only collects them.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.registry.stack",
        inputs: &[],
        outputs: &["module-registries"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["data.registry"],
};

/// Every declared platform, reflex and fallback module registry.
pub const STACK: &[&ModuleRegistry] = &[
    &REGISTRY,
    &crate::adapter_sensors::REGISTRY,
    &crate::attachment_lifecycle::REGISTRY,
    &crate::audit_chain::REGISTRY,
    &crate::autocalibrate::REGISTRY,
    &crate::bedrock_build::REGISTRY,
    &crate::build_diff::REGISTRY,
    &crate::calibration::REGISTRY,
    &crate::calibration_runner::REGISTRY,
    &crate::cli_dispatcher::REGISTRY,
    &crate::client_build::REGISTRY,
    &crate::client_memory::REGISTRY,
    &crate::client_preflight::REGISTRY,
    &crate::client_probe::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &crate::combat_fusion::REGISTRY,
    &crate::data_server::REGISTRY,
    &crate::deck_pipe_server::REGISTRY,
    &crate::deckbook_overlay::REGISTRY,
    &crate::desktop_uia::REGISTRY,
    &crate::dodge_world::REGISTRY,
    &crate::fixture_integrity::REGISTRY,
    &crate::focus_supervisor::REGISTRY,
    &crate::font_bootstrap::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &crate::host_telemetry::REGISTRY,
    &crate::hud_discovery::REGISTRY,
    &crate::knowledge_db::REGISTRY,
    &crate::leaf_executor::REGISTRY,
    &crate::legacy_asset_catalog::REGISTRY,
    &crate::ll_input_hooks::REGISTRY,
    &crate::loop_timing::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &crate::macro_cli::REGISTRY,
    &crate::mc_achievement_ops::REGISTRY,
    &crate::mcp_host::REGISTRY,
    &crate::mpck_tools::REGISTRY,
    &crate::offline_game_pack::REGISTRY,
    &crate::frame_inspect::REGISTRY,
    &crate::marionette::REGISTRY,
    &crate::menu_vlm::REGISTRY,
    &crate::minecraft_save::REGISTRY,
    &crate::navigation_inspect::REGISTRY,
    &crate::observed_control::REGISTRY,
    &crate::offline_core_tools::REGISTRY,
    &crate::offline_diego_tools::REGISTRY,
    &crate::offline_inspect::REGISTRY,
    &crate::offline_menu_tools::REGISTRY,
    &crate::offline_platform_tools::REGISTRY,
    &crate::offline_reflex_tools::REGISTRY,
    &crate::offline_vision_tools::REGISTRY,
    &crate::replay_harness::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &crate::trace_recorder::REGISTRY,
    &crate::onboard_attach::REGISTRY,
    &crate::operation_scheduler::REGISTRY,
    &crate::overlay_renderer::REGISTRY,
    &crate::overlay_window::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &crate::platform_runner::REGISTRY,
    &crate::remote_gateway::REGISTRY,
    &crate::replay_index::REGISTRY,
    &crate::resident_data_plane::REGISTRY,
    &crate::soak_harness::REGISTRY,
    &crate::steward_provider::REGISTRY,
    &crate::tray_host::REGISTRY,
    &crate::user_input_lease::REGISTRY,
    &crate::wasapi_loopback::REGISTRY,
    &crate::visual_invariant::REGISTRY,
    &crate::ocr_words::REGISTRY,
    &crate::hud_scale::REGISTRY,
    &crate::icon_gauge::REGISTRY,
    &crate::human_pace::REGISTRY,
    &crate::nav_controller::REGISTRY,
    &crate::position_hud::REGISTRY,
    &crate::wgc_capture::REGISTRY,
    &crate::win_edge_guards::REGISTRY,
    &crate::winrt_ocr::REGISTRY,
    &maelstrom_reflex::audio_capture::REGISTRY,
    &maelstrom_reflex::capture_service::REGISTRY,
    &maelstrom_reflex::combat_hand_vision::REGISTRY,
    &maelstrom_reflex::conjuration::REGISTRY,
    &maelstrom_reflex::diego_vision::REGISTRY,
    &maelstrom_reflex::flow_kinematics::REGISTRY,
    &maelstrom_reflex::frame_ring::REGISTRY,
    &maelstrom_reflex::inventory_lock_vision::REGISTRY,
    &maelstrom_reflex::kinetic_bus::REGISTRY,
    &maelstrom_reflex::onnx_detector::REGISTRY,
    &maelstrom_reflex::pane_signature::REGISTRY,
    &maelstrom_reflex::pane_subscription::REGISTRY,
    &maelstrom_reflex::quest_arrow_detector::REGISTRY,
    &maelstrom_reflex::reflex_coordinator::REGISTRY,
    &maelstrom_reflex::replay_ring::REGISTRY,
    &maelstrom_reflex::roi_perturbation::REGISTRY,
    &maelstrom_reflex::simd_hdc::REGISTRY,
    &maelstrom_reflex::target_tracker::REGISTRY,
    &maelstrom_reflex::visual_reflex::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::autonomy_replay::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::combat_decision_check::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::combat_receipt_audit::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::deck_rehearsal::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::input_comparison::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::maelstrom_bridge::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::pet_dance::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::routine_replay::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::sha256::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::turn_calibration::REGISTRY,
    #[cfg(feature = "w101-builtin")]
    &maelstrom_fallback::wad_reader::REGISTRY,
    &crate::hardware_probe::REGISTRY,
    &crate::input_lease::REGISTRY,
    &crate::keybind_import::REGISTRY,
    &crate::rust_installer::REGISTRY,
    &crate::scoped_hook::REGISTRY,
    &crate::session_lifecycle::REGISTRY,
    &crate::telemetry_oracle::REGISTRY,
    &crate::wasm_adapter::REGISTRY,
    &maelstrom_reflex::audio_reflex::REGISTRY,
    &maelstrom_reflex::loaned_frame_pool::REGISTRY,
    &maelstrom_reflex::optical_flow::REGISTRY,
    &maelstrom_reflex::template_finder::REGISTRY,
];
