//! `mcp_host`: Native Rust MCP server (`rmcp`, `PROP-M2M-BUS-01` Lane 3)
//! wired to workspace manifest validation (`AdapterManifest`), SQLite WAL replay
//! index (`ReplayIndexStore`), <1 ms ACH diagnosis, and `WasmAdapterHost`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.host.mcp",
        inputs: &["tool-calls"],
        outputs: &["tool-results"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Knowledge,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use std::path::PathBuf;

use maelstrom_core::ach_diagnosis::{diagnose_failure, AchSensorEvidence};
use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::decision_record::DecisionRecord;
use maelstrom_core::permission_floor::{PermissionActor, PermissionPolicy, PermissionVerdict};
#[cfg(feature = "w101-builtin")]
use maelstrom_w101::deck_encoder::{DeckDefinition, DeckEncoder};
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router, ServerHandler,
};
use serde::{Deserialize, Serialize};

/// Caller-bound least-privilege ceiling enforced by [`MaelstromMcpServer`] (`PROP-SEC-01`,
/// aligned with `G-2026-02` and `Observe` / `Play` orthogonality).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpToolPrivilege {
    /// Zero-input, zero-mutation read/inspection tools only.
    Observe = 0,
    /// Offline planning, dry-run simulation, and local artifact compilation (`Observe` + `Propose`).
    Propose = 1,
    /// Mutating / live runtime dispatch surfaces (`send_deck_pipe_command`, etc.).
    Actuate = 2,
}

/// Returns the canonical least-privilege tier required to invoke one registered MCP tool.
pub fn tool_privilege(tool_name: &str) -> McpToolPrivilege {
    match tool_name {
        "send_deck_pipe_command" => McpToolPrivilege::Actuate,
        "probe_wasm_adapter"
        | "encode_deck"
        | "build_knowledge_db"
        | "autofill_skeleton"
        | "onboard_attach_plan"
        | "evaluate_function_request"
        | "plc_rung_dryrun"
        | "run_sandbox_soak"
        | "run_dst_fault_simulation"
        | "run_multi_game_dst"
        | "mpck_pack_workspace"
        | "mpck_convert_si"
        | "mpck_invoke_wasm"
        | "replay_purge_expired"
        | "index_recorded_encounter"
        | "plan_garden_circle"
        | "plan_daily_circuit"
        | "solve_potion_motion_grid"
        | "compile_macro_demonstration"
        | "evaluate_offline_game_pack"
        | "evaluate_combat_turn"
        | "leaf_dry_run"
        | "leaf_execute_sequence_dry_run"
        | "w101_pet_dance_exit_eval"
        | "w101_scoped_hook_dryrun"
        | "w101_fishing_step"
        | "diego_build_recorded_pack"
        | "evaluate_reflex_cycle"
        | "w101_distill_demonstration"
        | "w101_plan_inventory_cleanup"
        | "w101_minigame_fishing_bridge"
        | "w101_plan_navigation_leg"
        | "w101_evaluate_autopilot_tick" => McpToolPrivilege::Propose,
        _ => McpToolPrivilege::Observe,
    }
}

use crate::knowledge_db::{build_knowledge_db, build_knowledge_revision_index};
use crate::replay_index::ReplayIndexStore;
use crate::wasm_adapter::WasmAdapterHost;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ValidateDecisionRecordArgs {
    pub record_json: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EncodeDeckArgs {
    pub normal: std::collections::HashMap<String, i32>,
    pub tc: std::collections::HashMap<String, i32>,
    pub item: std::collections::HashMap<String, i32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DecodeDeckArgs {
    pub encoded: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct BuildKnowledgeDbArgs {
    pub output_path: String,
    pub schema_path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PreflightClientExeArgs {
    pub exe_path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PlanGardenCircleArgs {
    pub request_json: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PlanDailyCircuitArgs {
    pub request_json: String,
}

/// Arguments for the `compile_macro_demonstration` MCP tool.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CompileMacroDemonstrationArgs {
    /// JSON payload containing recorded input events (`{"Events": [...]}` or array).
    pub inputs_json: String,
    /// JSON payload containing synchronized telemetry snapshots (`{"snapshots": [...]}` or array).
    pub telemetry_json: String,
    /// Optional title for the compiled macro graph.
    pub title: Option<String>,
    /// Optional 2D RDP simplification epsilon (world units, default 35.0).
    pub epsilon: Option<f64>,
}

/// Arguments for the `evaluate_offline_game_pack` MCP tool.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateOfflineGamePackArgs {
    /// Pack directory or `pack.json`.
    pub pack_path: String,
    /// Path to a recorded `session.json`.
    pub session_path: String,
    /// Optional expected-proposals JSON array path.
    pub expected_path: Option<String>,
}

/// Arguments for the `check_offline_pack_gates` MCP tool.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CheckOfflinePackGatesArgs {
    /// Pack directory containing `pack.json` and optional sessions.
    pub pack_dir: String,
    /// Optional expected-proposals JSON array path.
    pub expected_path: Option<String>,
}

/// Arguments for the `solve_potion_motion_grid` MCP tool.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SolvePotionMotionGridArgs {
    pub board: Vec<Vec<String>>,
    pub allow_wrapping: Option<bool>,
    pub limit: Option<usize>,
    pub max_displacement: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateCombatTurnArgs {
    pub pips: u32,
    pub school: String,
    pub player_hp: u32,
    pub player_max_hp: u32,
    pub enemy_hp: u32,
    pub card_name: String,
    pub card_pip_cost: u32,
    pub card_base_damage: u32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryKnowledgeDbArgs {
    pub db_path: String,
    pub search_term: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InspectDesktopWindowsArgs {
    pub parent_hwnd: u64,
    pub max_controls: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LeafDryRunArgs {
    pub slug: String,
    pub action_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct VerifyUserInstallArgs {
    pub install_dir: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ProbeAudioCueArgs {
    pub samples: Vec<f32>,
    pub sample_rate_hz: u32,
    pub target_hz: f32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendDeckPipeCommandArgs {
    pub pipe_name: String,
    pub command_json: String,
}

/// Arguments for reading a categorized `DataService` snapshot from a resident `RustJobDeckHost` (`Observe`).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReadResidentDataSnapshotArgs {
    /// Explicit Windows named pipe path (`\\.\pipe\...`). Optional if `data_root` is provided.
    pub pipe_name: Option<String>,
    /// Data root directory used to derive the canonical named pipe when `pipe_name` is omitted.
    pub data_root: Option<String>,
    /// Optional 32-bit `DataTopicMask` filter (`None` reads `DataTopicMask::ALL`).
    pub topic_mask: Option<u32>,
}

/// Arguments for inspecting a Minecraft Bedrock installation directory read-only (`Observe`).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InspectBedrockBuildDriftArgs {
    /// Bedrock installation directory containing `AppxManifest.xml` and `Minecraft.Windows.exe`.
    pub install_root: String,
    /// Optional expected build fingerprint (`"bedrock-...-sha256:<64hex>"` or `"auto"`).
    pub expected_fingerprint: Option<String>,
}

/// Arguments for decoding Minecraft save artifacts read-only (`Observe`).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DecodeMinecraftSaveFactsArgs {
    /// Optional `options.txt` text contents.
    pub options_text: Option<String>,
    /// Optional `stats/<uuid>.json` JSON string.
    pub stats_json: Option<String>,
    /// Optional `advancements/<uuid>.json` JSON string.
    pub advancements_json: Option<String>,
}

/// Arguments for validating a soft-coded Marionette `memory-bindings.json` profile (`Observe`).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ValidateMemoryPlaneProfileArgs {
    /// Optional workspace slug (`"w101"`) to load `<games_dir>/<slug>/memory-bindings.json`.
    pub slug: Option<String>,
    /// Optional inline `memory-bindings.json` text.
    pub profile_json: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ValidateAdapterManifestArgs {
    pub slug: Option<String>,
    pub manifest_json: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct W101PetDanceExitArgs {
    pub rounds_won: u32,
    pub goal: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct W101ScopedHookDryrunArgs {
    pub name: String,
    pub entry_addr: u64,
    pub expected_original_bytes: Vec<u8>,
    pub detour_bytes: Vec<u8>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateAdapterSensorsArgs {
    pub slug: String,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub hud_calib_json: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct W101FishingStepArgs {
    pub current_energy: u32,
    pub max_energy: Option<u32>,
    pub verified: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct W101MemoryDecodeArgs {
    pub addr: u64,
    pub pid: Option<u32>,
    pub base_addr: Option<u64>,
    pub memory_bytes: Option<Vec<u8>>,
    pub expected_duel_id: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LeafSequenceDryRunArgs {
    pub slug: String,
    pub actions: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct AutofillSkeletonArgs {
    pub trace_json: String,
    pub knowledge_json: Option<String>,
    pub knowledge_db_path: Option<String>,
    pub min_occurrences: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct OnboardAttachPlanArgs {
    pub slug: String,
    pub hwnd: Option<u64>,
    pub process_name: Option<String>,
    pub mode: Option<String>,
    pub profile: Option<String>,
    pub record_path: Option<String>,
    pub demo_trace_json: Option<String>,
    pub knowledge_db_path: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateFunctionRequestArgs {
    pub slug: String,
    pub envelope_json: String,
    pub ratios: Option<std::collections::HashMap<String, f64>>,
    pub texts: Option<std::collections::HashMap<String, String>>,
    pub modal_flags: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PlcRungDryRunArgs {
    pub rungs_json: String,
    pub tags: Option<std::collections::HashMap<String, f64>>,
    pub delta_time_ms: Option<f64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RunSandboxSoakArgs {
    pub total_ticks: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ProbeWasmAdapterArgs {
    pub wat_source: String,
    pub arg: i32,
    pub fuel_budget: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InspectWorkspaceArgs {
    pub slug: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryReplayArgs {
    pub workspace_slug: String,
    pub ach_hypothesis: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryEvidenceChainsArgs {
    pub workspace_slug: String,
    pub decision_id: Option<String>,
    pub episode_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DiagnoseWatchdogArgs {
    pub window_focused: bool,
    pub state_hash_surprise: bool,
    pub flow_stagnant: bool,
    pub audio_error_cue: bool,
    pub target_still_visible: bool,
    pub frame_latency_spike: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MpckPathArgs {
    pub path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MpckDiffArgs {
    pub left_path: String,
    pub right_path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MpckPackWorkspaceArgs {
    pub slug: String,
    pub output_path: String,
    pub decision_records_jsonl_path: Option<String>,
    pub audit_log_path: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MpckConvertSiArgs {
    pub si_path: String,
    pub output_path: String,
    pub game_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MpckVerifySidecarsArgs {
    pub mpck_path: String,
    pub sidecar_root: String,
    pub fuel_budget: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReproRedactTextArgs {
    pub text: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReplayPurgeExpiredArgs {
    pub now_ms: u64,
    pub ttl_ms: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RunDstFaultSimulationArgs {
    pub seed: u64,
    pub virtual_ticks: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RunMultiGameDstArgs {
    pub seed: u64,
    pub ticks_per_game: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateConformalDriftArgs {
    pub calibration_residuals: Vec<f64>,
    pub live_residuals: Vec<f64>,
    pub alpha: Option<f64>,
    pub ph_delta: Option<f64>,
    pub ph_lambda: Option<f64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateReplayScorecardArgs {
    pub report_json: String,
    pub baseline_report_json: Option<String>,
    pub min_labeled_cases: Option<usize>,
    pub min_labeled_coverage: Option<f64>,
    pub min_accuracy: Option<f64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateAnytimeBudgetArgs {
    pub total_budget_us: u32,
    pub baseline_us: u32,
    pub stages_json: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateMultiviewHardflowArgs {
    pub views_json: String,
    pub min_distinct_views: Option<usize>,
    pub proposed_action: String,
    pub admissible_actions: Vec<String>,
    pub safe_fallback: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ExportEpisodeTimelineArgs {
    pub workspace_slug: String,
    pub episode_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ValidateBuildSpecArgs {
    pub build_spec_json: String,
    #[serde(default)]
    pub bound_capabilities_json: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluatePortfolioScheduleArgs {
    pub candidates_json: String,
    pub context_json: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MpckInvokeWasmArgs {
    pub mpck_path: String,
    pub workspace_dir: String,
    pub blob_id: String,
    pub payload: String,
    #[serde(default)]
    pub fuel_budget: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CheckClientBuildStatusArgs {
    pub install_root: String,
    pub reviewed_exe_sha256: String,
    #[serde(default)]
    pub exe_relative_path: Option<String>,
    /// Baseline snapshot written by the pipe `client-build-capture-baseline` command.
    #[serde(default)]
    pub baseline_path: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateTargetTrackingArgs {
    pub samples_json: String,
    pub target_class_id: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InspectRecordedEncounterArgs {
    pub manifest_path: String,
    pub recording_dir: String,
    #[serde(default)]
    pub decision_time_ms: Option<u64>,
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct IndexRecordedEncounterArgs {
    pub manifest_path: String,
    pub recording_dir: String,
    #[serde(default)]
    pub pinned_golden: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryRecordedEncountersArgs {
    #[serde(default)]
    pub game_id: Option<String>,
    #[serde(default)]
    pub build_id: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Arguments for `query_legacy_ui_anchors`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryLegacyPathArgs {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub frame_width: Option<u32>,
    #[serde(default)]
    pub frame_height: Option<u32>,
}

/// Arguments for `query_w101_goal_cards` and `query_w101_find_placements`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryLegacySearchArgs {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub search: Option<String>,
}

/// Arguments for `query_wizwiki_creatures`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryWizWikiArgs {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub school: Option<String>,
    #[serde(default)]
    pub boss_only: Option<bool>,
    #[serde(default)]
    pub cheats_only: Option<bool>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Arguments for `inspect_legacy_routines`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InspectLegacyRoutinesArgs {
    #[serde(default)]
    pub dir: String,
}

/// Arguments for `diego_observe_frames`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DiegoObserveFramesArgs {
    #[serde(default)]
    pub pack_dir: String,
    #[serde(default)]
    pub frames: Vec<String>,
    #[serde(default)]
    pub threshold: Option<f64>,
}

/// Arguments for `diego_build_recorded_pack`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DiegoBuildRecordedPackArgs {
    #[serde(default)]
    pub replay_path: String,
    #[serde(default)]
    pub output_dir: Option<String>,
}

/// Arguments for `query_spatial_corridor`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QuerySpatialCorridorArgs {
    #[serde(default)]
    pub entities_json: String,
    #[serde(default)]
    pub min_x: f64,
    #[serde(default)]
    pub min_y: f64,
    #[serde(default)]
    pub max_x: f64,
    #[serde(default)]
    pub max_y: f64,
    #[serde(default)]
    pub redb_path: Option<String>,
    #[serde(default)]
    pub pack_key: Option<String>,
}

/// Arguments for `inspect_inventory_locks`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InspectInventoryLocksArgs {
    #[serde(default)]
    pub bgra_path: Option<String>,
    #[serde(default)]
    pub bgra_bytes: Option<Vec<u8>>,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub badge_rects: Vec<[f32; 4]>,
}

/// Arguments for `evaluate_reflex_cycle`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateReflexCycleArgs {
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub fill_bgra: Option<[u8; 4]>,
    #[serde(default)]
    pub now_ms: Option<f64>,
    #[serde(default)]
    pub is_focused: Option<bool>,
    #[serde(default)]
    pub click_norm: Option<[f32; 2]>,
}

/// Generic JSON payload wrapper for pure offline specialist evaluators.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SpecialistJsonPayloadArgs {
    #[serde(default)]
    pub request_json: String,
}

/// Arguments for `inspect_shadow_ecs_skeleton`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InspectShadowEcsSkeletonArgs {
    /// Workspace slug (`"w101"`, `"minecraft"`, `"dodge"`) under `games/`.
    #[serde(default)]
    pub slug: Option<String>,
    /// Optional inline `GameLexiconPack` JSON overriding `slug`.
    #[serde(default)]
    pub lexicon_json: Option<String>,
    /// Optional archetype ID (`"w101:enemy-variant-924"`) to instantiate before querying.
    #[serde(default)]
    pub spawn_archetype: Option<String>,
    /// Optional native lexicon label (`"reality.entity.hostile"`) to query in the world.
    #[serde(default)]
    pub query_component: Option<String>,
}

/// One reading supplied to `scan_skeleton_ladder`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SkeletonReadingArg {
    /// Sensor or binding key a lexicon mount names (`"vital.health_ratio"`).
    pub key: String,
    /// Number, bool, `[x, y, z]` or text.
    pub value: serde_json::Value,
    /// `"surface"` (sensors, the default) or `"process"` (Marionette bindings).
    #[serde(default)]
    pub plane: Option<String>,
}

/// Arguments for `scan_skeleton_ladder`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ScanSkeletonLadderArgs {
    /// Workspace slug under `games/` whose lexicon mounts the readings.
    pub slug: String,
    /// `SkeletonLadderProgram` JSON (rungs over soft-path tags plus `card.*` bindings).
    pub program_json: String,
    /// Readings to place on the skeleton before the scan.
    #[serde(default)]
    pub readings: Vec<SkeletonReadingArg>,
}

/// Arguments for `compose_vlm_som_preview`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ComposeVlmSomPreviewArgs {
    /// Workspace slug (`"w101"`, `"minecraft"`, `"dodge"`) under `games/`.
    #[serde(default)]
    pub slug: String,
    /// Frame width in pixels (`64..=4096`, default `320`).
    #[serde(default)]
    pub width: Option<usize>,
    /// Frame height in pixels (`24..=4096`, default `120`).
    #[serde(default)]
    pub height: Option<usize>,
}

/// Arguments for `profile_engine_workspace`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ProfileEngineWorkspaceArgs {
    /// Target workspace slug (`"new_game"`).
    #[serde(default)]
    pub workspace_id: String,
    /// Relative filenames found in the install/user folders.
    #[serde(default)]
    pub entries: Vec<String>,
    /// Optional `options.txt` / `.ini` config text to parse keybinds from.
    #[serde(default)]
    pub config_text: Option<String>,
    /// Whether `memory-bindings.json` exists.
    #[serde(default)]
    pub has_memory_bindings: Option<bool>,
}

/// Arguments for `evaluate_mc_achievement_corpus`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvaluateMcAchievementCorpusArgs {
    /// Optional path to `corpus_manifest.json` (defaults to `workspaces/minecraft-achievements/corpus_manifest.json`).
    #[serde(default)]
    pub corpus_path: Option<String>,
}

/// Arguments for `query_resident_data_plane`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryResidentDataPlaneArgs {
    /// Verb: `"catalog"`, `"wal-topics-latest"`, or `"wal-topics-since"`.
    #[serde(default)]
    pub verb: String,
    /// Optional workspace slug (`"w101"`, `"minecraft"`, `"dodge"`) for `"catalog"`.
    #[serde(default)]
    pub slug: Option<String>,
    /// Optional `<data_root>` containing `resident-observations.sqlite` for `"wal-*"` queries.
    #[serde(default)]
    pub data_root: Option<String>,
    /// Optional topic filter (`"context"`, `"resources"`, `"actions"`, `"governance"`).
    #[serde(default)]
    pub topic: Option<String>,
    /// Optional `after` cursor for `"wal-topics-since"`.
    #[serde(default)]
    pub after_seq: Option<i64>,
    /// Whether a target window is currently attached for `"catalog"` availability grading.
    #[serde(default)]
    pub window_attached: Option<bool>,
}

/// Arguments for `inspect_achievement_constellation`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InspectAchievementConstellationArgs {
    /// Target workspace slug (`"minecraft"`, `"w101"`, or `"dodge"`).
    #[serde(default)]
    pub workspace_id: Option<String>,
    /// Maximum recommended frontier sub-goals to return (defaults to `8`).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Optional paths to `qualification_receipt_<slug>.json` files to evaluate into the ledger.
    #[serde(default)]
    pub qualification_receipt_paths: Vec<String>,
    /// Whether in-world HUD presence was independently confirmed for those receipts (defaults to `false`).
    #[serde(default)]
    pub in_world_hud_confirmed: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct MaelstromMcpServer {
    pub tool_router: ToolRouter<Self>,
    workspaces: Vec<String>,
    games_dir: Option<PathBuf>,
    replay_db_path: Option<PathBuf>,
    privilege_ceiling: McpToolPrivilege,
}

#[tool_router]
impl MaelstromMcpServer {
    pub fn new(workspaces: Vec<String>) -> Self {
        Self::with_privilege_ceiling(workspaces, None, None, McpToolPrivilege::Propose)
    }

    pub fn with_paths(
        workspaces: Vec<String>,
        games_dir: Option<PathBuf>,
        replay_db_path: Option<PathBuf>,
    ) -> Self {
        Self::with_privilege_ceiling(
            workspaces,
            games_dir,
            replay_db_path,
            McpToolPrivilege::Propose,
        )
    }

    /// Explicit constructor-injected privilege ceiling (`Observe` / `Propose` / `Actuate`).
    pub fn with_privilege_ceiling(
        workspaces: Vec<String>,
        games_dir: Option<PathBuf>,
        replay_db_path: Option<PathBuf>,
        privilege_ceiling: McpToolPrivilege,
    ) -> Self {
        Self {
            tool_router: Self::tool_router(),
            workspaces,
            games_dir,
            replay_db_path,
            privilege_ceiling,
        }
    }

    #[tool(description = "List registered Maelstrom game workspaces")]
    async fn list_workspaces(&self) -> String {
        let discovered = self.discover_workspaces();
        serde_json::to_string(&discovered).unwrap_or_else(|_| "[]".to_string())
    }

    #[tool(description = "Inspect and validate a workspace manifest.json")]
    async fn inspect_workspace(
        &self,
        Parameters(args): Parameters<InspectWorkspaceArgs>,
    ) -> String {
        self.inspect_workspace_sync(&args.slug)
    }

    #[tool(
        description = "Query the SQLite WAL replay index by workspace and optional ACH hypothesis"
    )]
    async fn query_replay_index(&self, Parameters(args): Parameters<QueryReplayArgs>) -> String {
        self.query_replay_index_sync(&args.workspace_slug, args.ach_hypothesis.as_deref())
    }

    #[tool(description = "Run sub-millisecond ACH failure diagnosis on watchdog sensor evidence")]
    async fn diagnose_watchdog(
        &self,
        Parameters(args): Parameters<DiagnoseWatchdogArgs>,
    ) -> String {
        let hyp = diagnose_failure(&AchSensorEvidence {
            window_focused: args.window_focused,
            state_hash_surprise: args.state_hash_surprise,
            flow_stagnant: args.flow_stagnant,
            audio_error_cue: args.audio_error_cue,
            target_still_visible: args.target_still_visible,
            frame_latency_spike: args.frame_latency_spike,
        });
        serde_json::json!({
            "hypothesis": format!("{hyp:?}"),
            "prediction_cause": format!("{:?}", hyp.to_prediction_cause()),
        })
        .to_string()
    }

    #[tool(
        description = "Execute a sandboxed WAT/WASM adapter evaluate_tick probe under fuel metering"
    )]
    async fn probe_wasm_adapter(
        &self,
        Parameters(args): Parameters<ProbeWasmAdapterArgs>,
    ) -> String {
        self.probe_wasm_adapter_sync(
            &args.wat_source,
            args.arg,
            args.fuel_budget.unwrap_or(10_000),
        )
    }

    #[tool(description = "Validate a versioned DecisionRecord JSON payload")]
    async fn validate_decision_record(
        &self,
        Parameters(args): Parameters<ValidateDecisionRecordArgs>,
    ) -> String {
        self.validate_decision_record_sync(&args.record_json)
    }

    #[tool(description = "Encode a W101 deck definition into W101D Base64/zlib format")]
    async fn encode_deck(&self, Parameters(args): Parameters<EncodeDeckArgs>) -> String {
        #[cfg(feature = "w101-builtin")]
        {
            self.encode_deck_sync(DeckDefinition {
                normal: args.normal,
                tc: args.tc,
                item: args.item,
            })
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    #[tool(description = "Decode a W101D Base64/zlib deck string into card counts")]
    async fn decode_deck(&self, Parameters(args): Parameters<DecodeDeckArgs>) -> String {
        #[cfg(feature = "w101-builtin")]
        {
            self.decode_deck_sync(&args.encoded)
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    #[tool(description = "Compile game_knowledge_schema.sql into a verified SQLite database")]
    async fn build_knowledge_db(
        &self,
        Parameters(args): Parameters<BuildKnowledgeDbArgs>,
    ) -> String {
        self.build_knowledge_db_sync(
            std::path::Path::new(&args.output_path),
            std::path::Path::new(&args.schema_path),
        )
    }

    #[tool(description = "Run read-only PE signature preflight scan on a client executable")]
    async fn preflight_client_exe(
        &self,
        Parameters(args): Parameters<PreflightClientExeArgs>,
    ) -> String {
        self.preflight_client_exe_sync(std::path::Path::new(&args.exe_path))
    }

    #[tool(description = "Build a Wizard101 single-layer garden circle layout plan from JSON")]
    async fn plan_garden_circle(
        &self,
        Parameters(args): Parameters<PlanGardenCircleArgs>,
    ) -> String {
        self.plan_garden_circle_sync(&args.request_json)
    }

    #[tool(description = "Build a multi-wizard daily circuit sweep plan from JSON")]
    async fn plan_daily_circuit(
        &self,
        Parameters(args): Parameters<PlanDailyCircuitArgs>,
    ) -> String {
        self.plan_daily_circuit_sync(&args.request_json)
    }

    #[tool(description = "Report honest native OS perception, input, and capture capability flags")]
    async fn check_os_capabilities(&self) -> String {
        let caps = crate::client_memory::OsPerceptionCapabilities::current();
        serde_json::json!({
            "gdi_capture": caps.gdi_capture,
            "send_input_scancode": caps.send_input_scancode,
            "os_input_lease": caps.os_input_lease,
            "read_process_memory": caps.read_process_memory,
            "winrt_wgc_wired": caps.winrt_wgc_wired,
            "winrt_ocr_wired": caps.winrt_ocr_wired,
            "wasapi_process_loopback_wired": caps.wasapi_process_loopback_wired,
        })
        .to_string()
    }

    #[tool(
        description = "Compile synchronized input and telemetry JSON into a maelstrom.macro-graph.v1 routine"
    )]
    async fn compile_macro_demonstration(
        &self,
        Parameters(args): Parameters<CompileMacroDemonstrationArgs>,
    ) -> String {
        self.compile_macro_demonstration_sync(&args)
    }

    #[tool(
        description = "Replay a data-only game pack against a recorded session offline (no input is sent)"
    )]
    async fn evaluate_offline_game_pack(
        &self,
        Parameters(args): Parameters<EvaluateOfflineGamePackArgs>,
    ) -> String {
        self.evaluate_offline_game_pack_sync(&args)
    }

    #[tool(description = "Run the offline G1-G3 core pack contract gates for a pack directory")]
    async fn check_offline_pack_gates(
        &self,
        Parameters(args): Parameters<CheckOfflinePackGatesArgs>,
    ) -> String {
        self.check_offline_pack_gates_sync(&args)
    }

    #[tool(
        description = "Evaluate a Potion Motion board and return ranked row/column slide proposals"
    )]
    async fn solve_potion_motion_grid(
        &self,
        Parameters(args): Parameters<SolvePotionMotionGridArgs>,
    ) -> String {
        self.solve_potion_motion_grid_sync(&args)
    }

    #[tool(
        description = "Evaluate a single Wizard101 combat turn candidate via CombatTurnEvaluator"
    )]
    async fn evaluate_combat_turn(
        &self,
        Parameters(args): Parameters<EvaluateCombatTurnArgs>,
    ) -> String {
        self.evaluate_combat_turn_sync(&args)
    }

    #[tool(description = "Query entities in a compiled game_knowledge.db SQLite file")]
    async fn query_knowledge_db(
        &self,
        Parameters(args): Parameters<QueryKnowledgeDbArgs>,
    ) -> String {
        self.query_knowledge_db_sync(
            std::path::Path::new(&args.db_path),
            args.search_term.as_deref(),
        )
    }

    #[tool(description = "Inspect child HWND controls of a desktop window via Win32 UIA")]
    async fn inspect_desktop_windows(
        &self,
        Parameters(args): Parameters<InspectDesktopWindowsArgs>,
    ) -> String {
        let controls = crate::desktop_uia::inspect_child_controls(
            args.parent_hwnd,
            args.max_controls.unwrap_or(64),
        );
        let items: Vec<_> = controls
            .into_iter()
            .map(|c| {
                serde_json::json!({
                    "handle": c.handle,
                    "text": c.text,
                    "class_name": c.class_name,
                    "visible": c.visible,
                    "enabled": c.enabled,
                })
            })
            .collect();
        serde_json::json!({ "ok": true, "controls": items }).to_string()
    }

    #[tool(description = "Simulate one GlassBox leaf intent via MockRawBackend (zero OS input)")]
    async fn leaf_dry_run(&self, Parameters(args): Parameters<LeafDryRunArgs>) -> String {
        self.leaf_dry_run_sync(&args.slug, &args.action_id)
    }

    #[tool(description = "Verify a Pure-Rust per-user installation manifest and SHA-256 digests")]
    async fn verify_user_install(
        &self,
        Parameters(args): Parameters<VerifyUserInstallArgs>,
    ) -> String {
        match crate::rust_installer::verify_per_user_install(std::path::Path::new(
            &args.install_dir,
        )) {
            Ok(m) => serde_json::json!({
                "ok": true,
                "app_name": m.app_name,
                "version": m.version,
                "files": m.files.len(),
            })
            .to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    #[tool(
        description = "Evaluate normalized Goertzel audio-cue energy at target_hz over f32 PCM samples"
    )]
    async fn probe_audio_cue(&self, Parameters(args): Parameters<ProbeAudioCueArgs>) -> String {
        match crate::wasapi_loopback::goertzel_cue_energy(
            &args.samples,
            args.sample_rate_hz,
            args.target_hz,
        ) {
            Ok(energy) => serde_json::json!({ "ok": true, "energy": energy }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    #[tool(
        description = "Send one 4-byte LE framed JSON command to a running RustJobDeckHost named pipe"
    )]
    async fn send_deck_pipe_command(
        &self,
        Parameters(args): Parameters<SendDeckPipeCommandArgs>,
    ) -> String {
        self.send_deck_pipe_command_sync(&args.pipe_name, &args.command_json)
    }

    #[tool(
        description = "Validate an adapter manifest (live fingerprint gate, skills, facts, and 3d-action keymap anomalies)"
    )]
    async fn validate_adapter_manifest(
        &self,
        Parameters(args): Parameters<ValidateAdapterManifestArgs>,
    ) -> String {
        let manifest_res = if let Some(raw) = args.manifest_json.as_deref() {
            AdapterManifest::from_json(raw).map_err(|e| format!("{e:?}"))
        } else if let Some(slug) = args.slug.as_deref() {
            self.read_workspace_manifest(slug)
        } else {
            Err("provide either slug or manifest_json".into())
        };
        match manifest_res {
            Ok(m) => {
                let live_check = m.validate_live_qualification_ready();
                serde_json::json!({
                    "ok": true,
                    "game_id": m.game_id,
                    "live_ready": live_check.is_ok(),
                    "live_error": live_check.err(),
                    "fact_count": m.build_fact_definitions().len(),
                    "keymap_warnings": m.detect_3d_action_keymap_anomalies(),
                })
                .to_string()
            }
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    #[tool(
        description = "Evaluate AdapterManifest BGRA8 sensors using hud-calib.json ROIs natively in Rust"
    )]
    async fn evaluate_adapter_sensors(
        &self,
        Parameters(args): Parameters<EvaluateAdapterSensorsArgs>,
    ) -> String {
        let manifest = match self.read_workspace_manifest(&args.slug) {
            Ok(m) => m,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        // Measure the GUI scale from this frame's hotbar; the size-derived scale can be wrong
        // (4 instead of 3 for Minecraft at 2560x1380, MC-HUD-SCALE-20261207).
        let rois = match crate::hud_scale::resolve_hud_rois(
            &args.hud_calib_json,
            &args.bgra,
            args.width,
            args.height,
            None,
        ) {
            Ok((r, _)) => r,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        let readings = crate::adapter_sensors::evaluate_manifest_sensors(
            &manifest,
            &rois,
            &args.bgra,
            args.width,
            args.height,
        );
        serde_json::json!({ "ok": true, "readings": readings }).to_string()
    }

    #[tool(
        description = "Evaluate Wizard101 Pet Dance zero-waste exit policy (PromenadeWinOnly or MaxPetXp)"
    )]
    async fn w101_pet_dance_exit_eval(
        &self,
        Parameters(args): Parameters<W101PetDanceExitArgs>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("w101_pet_dance_exit_eval") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            let goal = if args
                .goal
                .as_deref()
                .is_some_and(|g| g.eq_ignore_ascii_case("max_xp"))
            {
                maelstrom_w101::minigame_domain::PetGameGoal::MaxPetXp
            } else {
                maelstrom_w101::minigame_domain::PetGameGoal::PromenadeWinOnly
            };
            let dec =
                maelstrom_w101::minigame_domain::evaluate_dance_game_exit(args.rounds_won, goal);
            serde_json::json!({ "ok": true, "decision": format!("{dec:?}") }).to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use mpck_invoke_wasm" }).to_string()
        }
    }

    #[tool(
        description = "Offline in-memory ScopedHookTransaction install + restore_and_verify dry-run"
    )]
    async fn w101_scoped_hook_dryrun(
        &self,
        Parameters(args): Parameters<W101ScopedHookDryrunArgs>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("w101_scoped_hook_dryrun") {
            return denied;
        }
        let initial = args.expected_original_bytes.clone();
        let spec = crate::scoped_hook::ScopedHookSpec {
            name: args.name,
            entry_addr: args.entry_addr,
            expected_original_bytes: args.expected_original_bytes,
            detour_bytes: args.detour_bytes,
        };
        match crate::scoped_hook::dry_run_hook_roundtrip(spec, &initial) {
            Ok(()) => serde_json::json!({ "ok": true, "verified_roundtrip": true }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    #[tool(
        description = "Inspect Wizard101 GardeningSessionOrchestrator phase and default energy reserve"
    )]
    async fn w101_gardening_status(&self) -> String {
        #[cfg(feature = "w101-builtin")]
        {
            let orch =
                maelstrom_w101::gardening_session_orchestrator::GardeningSessionOrchestrator::new(
                    maelstrom_w101::gardening_session_orchestrator::GardeningConfig::default(),
                );
            serde_json::json!({
                "ok": true,
                "phase": format!("{:?}", orch.phase()),
                "plant_count": orch.plant_count(),
                "min_energy_reserve": orch.config().policy.min_energy_reserve,
            })
            .to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use mpck_invoke_wasm" }).to_string()
        }
    }

    #[tool(
        description = "Evaluate one Wizard101 FishingSessionOrchestrator tick under DispatchSupervisor"
    )]
    async fn w101_fishing_step(&self, Parameters(args): Parameters<W101FishingStepArgs>) -> String {
        if let Err(denied) = self.authorize_tool("w101_fishing_step") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            let max_energy = args.max_energy.unwrap_or(100);
            let verified = args.verified.unwrap_or(false);
            let mut orch =
                maelstrom_w101::fishing_session_orchestrator::FishingSessionOrchestrator::new(
                    maelstrom_w101::fishing_session_orchestrator::FishingOrchestratorConfig::default(),
                    args.current_energy,
                    max_energy,
                );
            orch.start(0.0);
            let sup = maelstrom_core::dispatch_supervisor::DispatchSupervisor::new(
                maelstrom_core::dispatch_supervisor::OperatingMode::Normal,
            );
            let step = orch.step(0.0, args.current_energy, None, None, false, &sup, verified);
            serde_json::json!({
                "ok": true,
                "phase": format!("{:?}", orch.phase()),
                "events_emitted": step.events.len(),
            })
            .to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use mpck_invoke_wasm" }).to_string()
        }
    }

    #[tool(
        description = "Decode Wizard101 ActorBody pose via Win32ReadOnlyMemoryReader or SparseMockMemory"
    )]
    async fn w101_decode_pose(&self, Parameters(args): Parameters<W101MemoryDecodeArgs>) -> String {
        #[cfg(feature = "w101-builtin")]
        {
            if let Some(bytes) = args.memory_bytes.as_deref() {
                let mut mock = maelstrom_w101::memory_decoders::SparseMockMemory::default();
                mock.write_bytes(args.base_addr.unwrap_or(args.addr), bytes);
                match maelstrom_w101::memory_decoders::decode_actor_pose(&mut mock, args.addr) {
                    Ok(p) => {
                        serde_json::json!({ "ok": true, "x": p.x, "y": p.y, "z": p.z, "yaw": p.yaw })
                            .to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            } else {
                #[cfg(windows)]
                {
                    match crate::client_memory::Win32ReadOnlyMemoryReader::open_pid(args.pid.unwrap_or(0))
                        .and_then(|mut r| maelstrom_w101::memory_decoders::decode_actor_pose(&mut r, args.addr))
                    {
                        Ok(p) => serde_json::json!({ "ok": true, "x": p.x, "y": p.y, "z": p.z, "yaw": p.yaw }).to_string(),
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
                #[cfg(not(windows))]
                {
                    serde_json::json!({ "ok": false, "error": "rpm-windows-only" }).to_string()
                }
            }
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    #[tool(
        description = "Decode Wizard101 ClientZone path via Win32ReadOnlyMemoryReader or SparseMockMemory"
    )]
    async fn w101_decode_zone(&self, Parameters(args): Parameters<W101MemoryDecodeArgs>) -> String {
        #[cfg(feature = "w101-builtin")]
        {
            if let Some(bytes) = args.memory_bytes.as_deref() {
                let mut mock = maelstrom_w101::memory_decoders::SparseMockMemory::default();
                mock.write_bytes(args.base_addr.unwrap_or(args.addr), bytes);
                match maelstrom_w101::memory_decoders::decode_client_zone(&mut mock, args.addr) {
                    Ok(z) => {
                        serde_json::json!({ "ok": true, "zone_name": z.zone_name }).to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            } else {
                #[cfg(windows)]
                {
                    match crate::client_memory::Win32ReadOnlyMemoryReader::open_pid(
                        args.pid.unwrap_or(0),
                    )
                    .and_then(|mut r| {
                        maelstrom_w101::memory_decoders::decode_client_zone(&mut r, args.addr)
                    }) {
                        Ok(z) => {
                            serde_json::json!({ "ok": true, "zone_name": z.zone_name }).to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
                #[cfg(not(windows))]
                {
                    serde_json::json!({ "ok": false, "error": "rpm-windows-only" }).to_string()
                }
            }
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    #[tool(
        description = "Decode Wizard101 Duel struct via Win32ReadOnlyMemoryReader or SparseMockMemory"
    )]
    async fn w101_decode_duel(&self, Parameters(args): Parameters<W101MemoryDecodeArgs>) -> String {
        #[cfg(feature = "w101-builtin")]
        {
            if let Some(bytes) = args.memory_bytes.as_deref() {
                let mut mock = maelstrom_w101::memory_decoders::SparseMockMemory::default();
                mock.write_bytes(args.base_addr.unwrap_or(args.addr), bytes);
                match maelstrom_w101::memory_decoders::decode_duel_struct(&mut mock, args.addr, args.expected_duel_id) {
                    Ok(d) => serde_json::json!({ "ok": true, "duel_id": d.duel_id, "round": d.round_number, "phase": format!("{:?}", d.phase), "participants": d.participant_owner_ids.len() }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            } else {
                #[cfg(windows)]
                {
                    match crate::client_memory::Win32ReadOnlyMemoryReader::open_pid(args.pid.unwrap_or(0))
                        .and_then(|mut r| maelstrom_w101::memory_decoders::decode_duel_struct(&mut r, args.addr, args.expected_duel_id))
                    {
                        Ok(d) => serde_json::json!({ "ok": true, "duel_id": d.duel_id, "round": d.round_number, "phase": format!("{:?}", d.phase), "participants": d.participant_owner_ids.len() }).to_string(),
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
                #[cfg(not(windows))]
                {
                    serde_json::json!({ "ok": false, "error": "rpm-windows-only" }).to_string()
                }
            }
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    #[tool(
        description = "Simulate an ordered sequence of GlassBox leaf intents via MockRawBackend (zero OS input)"
    )]
    async fn leaf_execute_sequence_dry_run(
        &self,
        Parameters(args): Parameters<LeafSequenceDryRunArgs>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("leaf_execute_sequence_dry_run") {
            return denied;
        }
        let manifest = match self.read_workspace_manifest(&args.slug) {
            Ok(m) => m,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        let steps: Vec<crate::leaf_executor::LeafStep<'_>> = args
            .actions
            .iter()
            .map(|a| crate::leaf_executor::LeafStep {
                intent: crate::leaf_executor::LeafIntent::ManifestAction {
                    action_id: a.as_str(),
                },
                postcondition: None,
            })
            .collect();
        let mock = std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
        let act = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
            mock,
            crate::safe_input_actuator::SafeActuatorConfig::default(),
        );
        let lease = maelstrom_core::capability_token::InputLeaseToken::acquire(
            1,
            "mcp-seq-dry-run",
            0,
            5_000,
        );
        let ll = crate::ll_input_hooks::LlHookSharedState::new(0);
        let empty = std::collections::BTreeMap::new();
        let receipts = crate::leaf_executor::execute_verified_leaf_sequence(
            &manifest, &steps, 1, &lease, &ll, &act, &empty, &empty, true, 1,
        );
        serde_json::json!({ "ok": true, "dry_run": true, "receipts": receipts }).to_string()
    }

    #[tool(
        description = "Generate Candidate-only skeleton bindings, sensors, decks, and digest-sealed VirtualPatchSet from a demo trace (zero manifest mutation)"
    )]
    async fn autofill_skeleton(
        &self,
        Parameters(args): Parameters<AutofillSkeletonArgs>,
    ) -> String {
        self.autofill_skeleton_sync(
            &args.trace_json,
            args.knowledge_json.as_deref(),
            args.knowledge_db_path.as_deref(),
            args.min_occurrences.unwrap_or(2),
        )
    }

    #[tool(
        description = "Evaluate a self-contained AttachPacket onboarding plan (Observe default, zero OS input) and return OnboardSessionReport"
    )]
    async fn onboard_attach_plan(
        &self,
        Parameters(args): Parameters<OnboardAttachPlanArgs>,
    ) -> String {
        self.onboard_attach_plan_sync(&args)
    }

    #[tool(
        description = "Resolve an OperationEnvelopeV1 TypedFunctionRequest against workspace bindings and preconditions (zero OS input)"
    )]
    async fn evaluate_function_request(
        &self,
        Parameters(args): Parameters<EvaluateFunctionRequestArgs>,
    ) -> String {
        self.evaluate_function_request_sync(&args)
    }

    #[tool(
        description = "Dry-run IEC 61131-3 PLC ladder rungs against frozen input tags and surface exact blocked contacts and coil deltas (zero OS input)"
    )]
    async fn plc_rung_dryrun(&self, Parameters(args): Parameters<PlcRungDryRunArgs>) -> String {
        self.plc_rung_dryrun_sync(&args)
    }

    #[tool(
        description = "Query persisted 5W1H+BDA EvidenceChain DAG links and Shadow Mode disagreement bookmarks from ReplayIndexStore"
    )]
    async fn query_evidence_chains(
        &self,
        Parameters(args): Parameters<QueryEvidenceChainsArgs>,
    ) -> String {
        self.query_evidence_chains_sync(
            &args.workspace_slug,
            args.decision_id.as_deref(),
            args.episode_id.as_deref(),
        )
    }

    #[tool(
        description = "Execute an offline multi-thousand-tick Gremlin soak verifying panic key release, zero-idle wakeups, and RSS/handle bounds (zero OS input)"
    )]
    async fn run_sandbox_soak(&self, Parameters(args): Parameters<RunSandboxSoakArgs>) -> String {
        self.run_sandbox_soak_sync(args.total_ticks.unwrap_or(1_000))
    }

    #[tool(
        description = "Inspect a Maelstrom Pack Cartridge (.mpck) v1 header, SHA-256 block table, and admission metadata (Observe, zero mutation)"
    )]
    async fn mpck_inspect(&self, Parameters(args): Parameters<MpckPathArgs>) -> String {
        self.mpck_inspect_sync(&args.path)
    }

    #[tool(
        description = "Verify a Maelstrom Pack Cartridge (.mpck) across Integrity, Schema, Capability, Replay, and Admission typestates (Observe, report-first)"
    )]
    async fn mpck_verify(&self, Parameters(args): Parameters<MpckPathArgs>) -> String {
        self.mpck_verify_sync(&args.path)
    }

    #[tool(
        description = "Diff two Maelstrom Pack Cartridges (.mpck) across all 6 SHA-256 blocks, capabilities, and audit tips (Observe)"
    )]
    async fn mpck_diff(&self, Parameters(args): Parameters<MpckDiffArgs>) -> String {
        self.mpck_diff_sync(&args.left_path, &args.right_path)
    }

    #[tool(
        description = "Compile a workspace directory (games/<slug> + optional decision_record.jsonl & audit chain) into a sealed .mpck v1 cartridge (Propose)"
    )]
    async fn mpck_pack_workspace(
        &self,
        Parameters(args): Parameters<MpckPackWorkspaceArgs>,
    ) -> String {
        self.mpck_pack_workspace_sync(&args)
    }

    #[tool(
        description = "Convert an Aaroneous SINT v3 (.si) file into a Maelstrom Candidate .mpck cartridge, rejecting v2 and stripping unmeasured self-test flags (Propose)"
    )]
    async fn mpck_convert_si(&self, Parameters(args): Parameters<MpckConvertSiArgs>) -> String {
        self.mpck_convert_si_sync(&args)
    }

    #[tool(
        description = "Verify SHA-256 digests, SPDX licenses, fuel-bounded WASM dry-run, and native opcode safety of external sidecars referenced by an .mpck cartridge"
    )]
    async fn mpck_verify_sidecars(
        &self,
        Parameters(args): Parameters<MpckVerifySidecarsArgs>,
    ) -> String {
        self.mpck_verify_sidecars_sync(
            &args.mpck_path,
            &args.sidecar_root,
            args.fuel_budget.unwrap_or(10_000),
        )
    }

    #[tool(
        description = "Hash an installed client executable read-only and classify it Tier 0-3 against a reviewed SHA-256; checks asset drift only against a supplied baseline and writes nothing (Observe)"
    )]
    async fn check_client_build_status(
        &self,
        Parameters(args): Parameters<CheckClientBuildStatusArgs>,
    ) -> String {
        self.check_client_build_status_sync(
            &args.install_root,
            &args.reviewed_exe_sha256,
            args.exe_relative_path.as_deref(),
            args.baseline_path.as_deref(),
        )
    }

    #[tool(
        description = "Evaluate ByteTrack + 2D Kalman moving-target occlusion and latency-jitter replay vs raw centroid chasing"
    )]
    async fn evaluate_target_tracking_replay(
        &self,
        Parameters(args): Parameters<EvaluateTargetTrackingArgs>,
    ) -> String {
        self.evaluate_target_tracking_replay_sync(
            &args.samples_json,
            args.target_class_id.unwrap_or(0),
        )
    }

    #[tool(
        description = "Scrub PII, secrets, non-loopback IPs, and Windows user paths from repro/log text (PROP-SEC-01, Observe)"
    )]
    async fn repro_redact_text(&self, Parameters(args): Parameters<ReproRedactTextArgs>) -> String {
        self.repro_redact_text_sync(&args.text)
    }

    #[tool(
        description = "Auto-purge unpinned expired episodes and cascaded shadow bookmarks from the SQLite WAL replay index while preserving pinned golden fixtures (PROP-SEC-01, Propose)"
    )]
    async fn replay_purge_expired(
        &self,
        Parameters(args): Parameters<ReplayPurgeExpiredArgs>,
    ) -> String {
        self.replay_purge_expired_sync(args.now_ms, args.ttl_ms)
    }

    #[tool(
        description = "Run a seed-reproducible offline Deterministic Simulation Test (DST) injecting WGC/HDR/focus/stall/panic/WAL faults and verifying zero stuck keys (Propose)"
    )]
    async fn run_dst_fault_simulation(
        &self,
        Parameters(args): Parameters<RunDstFaultSimulationArgs>,
    ) -> String {
        self.run_dst_fault_simulation_sync(args.seed, args.virtual_ticks.unwrap_or(160))
    }

    #[tool(
        description = "Execute a closed-loop multi-game digital-twin simulation across W101, Minecraft, and Dodge (Propose, zero live input)"
    )]
    async fn run_multi_game_dst(
        &self,
        Parameters(args): Parameters<RunMultiGameDstArgs>,
    ) -> String {
        self.run_multi_game_dst_sync(args.seed, args.ticks_per_game.unwrap_or(150))
    }

    #[tool(
        description = "Evaluate live sensor/prediction residuals against Split-Conformal bounds and Page-Hinkley drift detection to emit a GlassBox CardRecheckVerdict (Observe)"
    )]
    async fn evaluate_conformal_drift(
        &self,
        Parameters(args): Parameters<EvaluateConformalDriftArgs>,
    ) -> String {
        self.evaluate_conformal_drift_sync(
            &args.calibration_residuals,
            &args.live_residuals,
            args.alpha.unwrap_or(0.05),
            args.ph_delta.unwrap_or(0.01),
            args.ph_lambda.unwrap_or(0.4),
        )
    }

    #[tool(
        description = "Validate and score an offline replay-scorecard-v1 JSON report in pure Rust with 1:1 parity against tools/replay_scorecard.py (Observe)"
    )]
    async fn evaluate_replay_scorecard(
        &self,
        Parameters(args): Parameters<EvaluateReplayScorecardArgs>,
    ) -> String {
        self.evaluate_replay_scorecard_with_baseline_sync(
            &args.report_json,
            args.baseline_report_json.as_deref(),
            args.min_labeled_cases.unwrap_or(20),
            args.min_labeled_coverage.unwrap_or(0.5),
            args.min_accuracy.unwrap_or(0.95),
        )
    }

    #[tool(
        description = "Evaluate a copper-rs-inspired Anytime Computation + PGS tick budget schedule (Observe)"
    )]
    async fn evaluate_anytime_budget(
        &self,
        Parameters(args): Parameters<EvaluateAnytimeBudgetArgs>,
    ) -> String {
        self.evaluate_anytime_budget_sync(args.total_budget_us, args.baseline_us, &args.stages_json)
    }

    #[tool(
        description = "Evaluate MIT UQ-DAAAM multi-view sensor agreement (Confirmed vs Unknown) and HardFlow final-action constraint projection (Observe)"
    )]
    async fn evaluate_multiview_hardflow(
        &self,
        Parameters(args): Parameters<EvaluateMultiviewHardflowArgs>,
    ) -> String {
        self.evaluate_multiview_hardflow_sync(
            &args.views_json,
            args.min_distinct_views.unwrap_or(2),
            &args.proposed_action,
            &args.admissible_actions,
            args.safe_fallback.as_deref(),
        )
    }

    #[tool(
        description = "Probe host CPU/SIMD/RAM/DXGI-VRAM hardware and return the game-first self-scaling AutoScalePlan (Observe)"
    )]
    async fn inspect_hardware_autoscale(&self) -> String {
        self.inspect_hardware_autoscale_sync()
    }

    #[tool(
        description = "Export a unified deterministic JSONL episode timeline uniting provenance, evidence chains, and shadow bookmarks for MCAP/Rerun offline scrubbing (Observe)"
    )]
    async fn export_episode_timeline(
        &self,
        Parameters(args): Parameters<ExportEpisodeTimelineArgs>,
    ) -> String {
        self.export_episode_timeline_sync(&args.workspace_slug, &args.episode_id)
    }

    #[tool(
        description = "Validate a declarative PROP-UNIVERSAL-GOAL-01 BuildSpec against bound adapter capabilities fail-closed (Observe)"
    )]
    async fn validate_build_spec(
        &self,
        Parameters(args): Parameters<ValidateBuildSpecArgs>,
    ) -> String {
        self.validate_build_spec_sync(
            &args.build_spec_json,
            args.bound_capabilities_json.as_deref(),
        )
    }

    #[tool(
        description = "Evaluate multi-workspace / multi-wizard UniversalGoal candidates with hard safety vetoes and clamped utility scoring (Observe)"
    )]
    async fn evaluate_portfolio_schedule(
        &self,
        Parameters(args): Parameters<EvaluatePortfolioScheduleArgs>,
    ) -> String {
        self.evaluate_portfolio_schedule_sync(&args.candidates_json, &args.context_json)
    }

    #[tool(
        description = "Execute a SHA-256-verified .mpck external WASM capability sidecar inside WasmAdapterHost under fuel and memory ceilings (Propose)"
    )]
    async fn mpck_invoke_wasm(&self, Parameters(args): Parameters<MpckInvokeWasmArgs>) -> String {
        self.mpck_invoke_wasm_sync(
            &args.mpck_path,
            &args.workspace_dir,
            &args.blob_id,
            &args.payload,
            args.fuel_budget.unwrap_or(50_000),
        )
    }

    #[tool(
        description = "Verify disk SHA-256 hashes of a PROP-RECORDING-ENV-01 manifest and inspect one causal virtual-time observation under a single-provider or fused ablation mode (Observe)"
    )]
    async fn inspect_recorded_encounter(
        &self,
        Parameters(args): Parameters<InspectRecordedEncounterArgs>,
    ) -> String {
        self.inspect_recorded_encounter_sync(
            &args.manifest_path,
            &args.recording_dir,
            args.decision_time_ms,
            args.mode.as_deref().unwrap_or("fused_all"),
        )
    }

    #[tool(
        description = "Verify and index a hash-pinned PROP-RECORDING-ENV-01 manifest into the SQLite WAL replay index (Propose)"
    )]
    async fn index_recorded_encounter(
        &self,
        Parameters(args): Parameters<IndexRecordedEncounterArgs>,
    ) -> String {
        self.index_recorded_encounter_sync(
            &args.manifest_path,
            &args.recording_dir,
            args.pinned_golden.unwrap_or(false),
        )
    }

    #[tool(
        description = "Query indexed PROP-RECORDING-ENV-01 recorded encounters from the SQLite WAL replay index (Observe)"
    )]
    async fn query_recorded_encounters(
        &self,
        Parameters(args): Parameters<QueryRecordedEncountersArgs>,
    ) -> String {
        self.query_recorded_encounters_sync(
            args.game_id.as_deref(),
            args.build_id.as_deref(),
            args.limit.unwrap_or(50),
        )
    }

    #[tool(
        description = "Load and validate ProjectMaelstrom ui_anchors.v1.json, optionally resolving pixel ROIs (Observe)"
    )]
    async fn query_legacy_ui_anchors(
        &self,
        Parameters(args): Parameters<QueryLegacyPathArgs>,
    ) -> String {
        self.query_legacy_ui_anchors_sync(&args.path, args.frame_width, args.frame_height)
    }

    #[tool(
        description = "Search ProjectMaelstrom W101GoalCards.json goal definitions offline (Observe)"
    )]
    async fn query_w101_goal_cards(
        &self,
        Parameters(args): Parameters<QueryLegacySearchArgs>,
    ) -> String {
        self.query_w101_goal_cards_sync(&args.path, args.search)
    }

    #[tool(
        description = "Search ProjectMaelstrom wizwiki_companion.json creatures and boss cheats offline (Observe)"
    )]
    async fn query_wizwiki_creatures(
        &self,
        Parameters(args): Parameters<QueryWizWikiArgs>,
    ) -> String {
        self.query_wizwiki_creatures_sync(
            &args.path,
            args.search,
            args.school,
            args.boss_only.unwrap_or(false),
            args.cheats_only.unwrap_or(false),
            args.limit.unwrap_or(25),
        )
    }

    #[tool(
        description = "Search ProjectMaelstrom W101FindPlacements.json quest-item area placements offline (Observe)"
    )]
    async fn query_w101_find_placements(
        &self,
        Parameters(args): Parameters<QueryLegacySearchArgs>,
    ) -> String {
        self.query_w101_find_placements_sync(&args.path, args.search)
    }

    #[tool(
        description = "Validate and summarize retained ProjectMaelstrom RoutineGraph JSON files in a directory (Observe)"
    )]
    async fn inspect_legacy_routines(
        &self,
        Parameters(args): Parameters<InspectLegacyRoutinesArgs>,
    ) -> String {
        self.inspect_legacy_routines_sync(&args.dir)
    }

    #[tool(
        description = "Run offline Dueling Diego example-based observer over saved PNG frames (Observe, zero input)"
    )]
    async fn diego_observe_frames(
        &self,
        Parameters(args): Parameters<DiegoObserveFramesArgs>,
    ) -> String {
        self.diego_observe_frames_sync(&args.pack_dir, &args.frames, args.threshold)
    }

    #[tool(
        description = "Build and validate a schema-2 Dueling Diego recorded pack from a saved replay JSON (Propose, zero input)"
    )]
    async fn diego_build_recorded_pack(
        &self,
        Parameters(args): Parameters<DiegoBuildRecordedPackArgs>,
    ) -> String {
        self.diego_build_recorded_pack_sync(&args.replay_path, args.output_dir.as_deref())
    }

    #[tool(
        description = "Query 2D entity bounding-box corridors and optional redb PackStore entries offline (Observe)"
    )]
    async fn query_spatial_corridor(
        &self,
        Parameters(args): Parameters<QuerySpatialCorridorArgs>,
    ) -> String {
        self.query_spatial_corridor_sync(&args)
    }

    #[tool(
        description = "Inspect Wizard101 backpack gold padlock badges on a saved or inline BGRA frame (Observe)"
    )]
    async fn inspect_inventory_locks(
        &self,
        Parameters(args): Parameters<InspectInventoryLocksArgs>,
    ) -> String {
        self.inspect_inventory_locks_sync(&args)
    }

    #[tool(
        description = "Evaluate one deterministic offline ReflexCoordinator 3x3 pane + DispatchSupervisor cycle (Propose)"
    )]
    async fn evaluate_reflex_cycle(
        &self,
        Parameters(args): Parameters<EvaluateReflexCycleArgs>,
    ) -> String {
        self.evaluate_reflex_cycle_sync(&args)
    }

    #[tool(
        description = "Distill recorded Wizard101 walkthrough samples into WorldTopologyPack corridors, portals, and SpellbookCards (Propose)"
    )]
    async fn w101_distill_demonstration(
        &self,
        Parameters(args): Parameters<SpecialistJsonPayloadArgs>,
    ) -> String {
        self.w101_distill_demonstration_sync(&args.request_json)
    }

    #[tool(
        description = "Plan Wizard101 gear upgrades, native padlock whitelisting, and gold-safe backpack cleanup (Propose)"
    )]
    async fn w101_plan_inventory_cleanup(
        &self,
        Parameters(args): Parameters<SpecialistJsonPayloadArgs>,
    ) -> String {
        self.w101_plan_inventory_cleanup_sync(&args.request_json)
    }

    #[tool(
        description = "Evaluate Wizard101 acoustic/kinematic fishing step via minigame_and_fishing_bridge JSON contract (Propose)"
    )]
    async fn w101_minigame_fishing_bridge(
        &self,
        Parameters(args): Parameters<SpecialistJsonPayloadArgs>,
    ) -> String {
        self.w101_minigame_fishing_bridge_sync(&args.request_json)
    }

    #[tool(
        description = "Plan epoch-fenced Wizard101 navigation leg and 3-stage stall recovery via NavigationConductor (Propose)"
    )]
    async fn w101_plan_navigation_leg(
        &self,
        Parameters(args): Parameters<SpecialistJsonPayloadArgs>,
    ) -> String {
        self.w101_plan_navigation_leg_sync(&args.request_json)
    }

    #[tool(
        description = "Evaluate one stateless Wizard101 quest/combat/dungeon autopilot tick with unread-vitals and Crown-Shop guards (Propose)"
    )]
    async fn w101_evaluate_autopilot_tick(
        &self,
        Parameters(args): Parameters<SpecialistJsonPayloadArgs>,
    ) -> String {
        self.w101_evaluate_autopilot_tick_sync(&args.request_json)
    }

    #[tool(
        description = "Read a categorized DataService snapshot from a resident RustJobDeckHost over its named pipe without Actuate privilege (Observe)"
    )]
    async fn read_resident_data_snapshot(
        &self,
        Parameters(args): Parameters<ReadResidentDataSnapshotArgs>,
    ) -> String {
        self.read_resident_data_snapshot_sync(
            args.pipe_name.as_deref(),
            args.data_root.as_deref(),
            args.topic_mask,
        )
    }

    #[tool(
        description = "Inspect the Marionette 16-verb per-game capability matrix and default HostAttachmentLifecycle state (Observe)"
    )]
    async fn inspect_marionette_matrix(&self) -> String {
        self.inspect_marionette_matrix_sync()
    }

    #[tool(
        description = "Inspect a Minecraft Bedrock install directory (AppxManifest.xml + Minecraft.Windows.exe SHA-256 & drift tier) read-only (Observe)"
    )]
    async fn inspect_bedrock_build_drift(
        &self,
        Parameters(args): Parameters<InspectBedrockBuildDriftArgs>,
    ) -> String {
        self.inspect_bedrock_build_drift_sync(
            &args.install_root,
            args.expected_fingerprint.as_deref(),
        )
    }

    #[tool(
        description = "Decode Minecraft options.txt, stats JSON, and advancements JSON into structured world facts and logical observations (Observe)"
    )]
    async fn decode_minecraft_save_facts(
        &self,
        Parameters(args): Parameters<DecodeMinecraftSaveFactsArgs>,
    ) -> String {
        self.decode_minecraft_save_facts_sync(
            args.options_text.as_deref(),
            args.stats_json.as_deref(),
            args.advancements_json.as_deref(),
        )
    }

    #[tool(
        description = "Validate a soft-coded Marionette memory-bindings.json profile and verify read-only pointer-chain contract registration (Observe)"
    )]
    async fn validate_memory_plane_profile(
        &self,
        Parameters(args): Parameters<ValidateMemoryPlaneProfileArgs>,
    ) -> String {
        self.validate_memory_plane_profile_sync(args.slug.as_deref(), args.profile_json.as_deref())
    }

    #[tool(
        description = "Instantiate a game's Shadow-ECS skeleton and dual-plane (Maelstrom Surface + Marionette Process) lexicon mounts, optionally spawning an archetype and running a native component query (Observe)"
    )]
    async fn inspect_shadow_ecs_skeleton(
        &self,
        Parameters(args): Parameters<InspectShadowEcsSkeletonArgs>,
    ) -> String {
        self.inspect_shadow_ecs_skeleton_sync(&args)
    }

    #[tool(
        description = "Dry-run a game-neutral ladder program over a pack's skeleton: place readings on the lexicon mounts, project soft-path tags, scan the rungs and return the card requests (Observe; sends nothing)"
    )]
    async fn scan_skeleton_ladder(
        &self,
        Parameters(args): Parameters<ScanSkeletonLadderArgs>,
    ) -> String {
        self.scan_skeleton_ladder_sync(&args)
    }

    #[tool(
        description = "Render a cold-path 3-layer VLM Set-of-Mark ([A#]) preview over a synthetic BGRA frame for a workspace lexicon (Observe)"
    )]
    async fn compose_vlm_som_preview(
        &self,
        Parameters(args): Parameters<ComposeVlmSomPreviewArgs>,
    ) -> String {
        self.compose_vlm_som_preview_sync(&args)
    }

    #[tool(
        description = "Classify an install directory's engine family, priming tier (Tier1..Tier3), and starter GameLexiconPack + ExternalPrior audit (Observe)"
    )]
    async fn profile_engine_workspace(
        &self,
        Parameters(args): Parameters<ProfileEngineWorkspaceArgs>,
    ) -> String {
        self.profile_engine_workspace_sync(&args)
    }

    #[tool(
        description = "Validate, compile, and run calibration-vs-holdout replay_scorecard grading over the disposable Minecraft achievement corpus (Observe)"
    )]
    async fn evaluate_mc_achievement_corpus(
        &self,
        Parameters(args): Parameters<EvaluateMcAchievementCorpusArgs>,
    ) -> String {
        self.evaluate_mc_achievement_corpus_sync(&args)
    }

    #[tool(
        description = "Query the PROP-RESIDENT-RUNTIME-01 collector fact catalog (with explicit unavailability reasons) or read resident-observations.sqlite WAL lock-free (Observe)"
    )]
    async fn query_resident_data_plane(
        &self,
        Parameters(args): Parameters<QueryResidentDataPlaneArgs>,
    ) -> String {
        self.query_resident_data_plane_sync(&args)
    }

    #[tool(
        description = "Inspect the 212-node Skyrim-style Cross-Game Achievement Constellation DAG (Sight, Stride, Craft, Aegis, Bridge) and ranked frontier sub-goals for a workspace (Observe)"
    )]
    async fn inspect_achievement_constellation(
        &self,
        Parameters(args): Parameters<InspectAchievementConstellationArgs>,
    ) -> String {
        self.inspect_achievement_constellation_sync(&args)
    }

    #[tool(description = "Return Maelstrom native MCP host status and lane capabilities")]
    async fn system_introspect(&self) -> String {
        let catalog = self.tool_privilege_catalog();
        serde_json::json!({
            "host": "maelstrom-platform",
            "bus": "rmcp-native",
            "workspace_count": self.discover_workspaces().len(),
            "replay_index_bound": self.replay_db_path.is_some(),
            "wasm_sandbox_available": true,
            "privilege_ceiling": self.privilege_ceiling,
            "tool_count": catalog.len(),
        })
        .to_string()
    }
}

impl MaelstromMcpServer {
    pub fn privilege_ceiling(&self) -> McpToolPrivilege {
        self.privilege_ceiling
    }

    /// Borrows the configured `games/` workspace root if present.
    pub fn games_dir(&self) -> Option<&std::path::Path> {
        self.games_dir.as_deref()
    }

    /// Borrows the configured SQLite WAL replay database path if bound.
    pub fn replay_db_path(&self) -> Option<&std::path::Path> {
        self.replay_db_path.as_deref()
    }

    /// Fails closed when a tool's required [`McpToolPrivilege`] exceeds this server's
    /// constructor-injected ceiling or targets an immutable [`PermissionPolicy`] floor-denied verb.
    pub fn authorize_tool(&self, tool_name: &str) -> Result<(), String> {
        if PermissionPolicy::is_floor_denied(tool_name) {
            return Err(serde_json::json!({
                "ok": false,
                "error": "floor_denied",
                "tool": tool_name,
            })
            .to_string());
        }
        let required = tool_privilege(tool_name);
        if required > self.privilege_ceiling {
            return Err(serde_json::json!({
                "ok": false,
                "error": "privilege_denied",
                "tool": tool_name,
                "required": required,
                "ceiling": self.privilege_ceiling,
            })
            .to_string());
        }
        Ok(())
    }

    /// Evaluates a caller-scoped semantic action against the runtime `Deny > Ask > Allow` policy.
    pub fn evaluate_action_policy(
        &self,
        actor: &PermissionActor,
        action: &str,
        policy: &PermissionPolicy,
    ) -> PermissionVerdict {
        policy.evaluate(actor, action)
    }

    /// Returns `(tool_name, required_privilege, permitted_under_ceiling)` for every registered tool.
    pub fn tool_privilege_catalog(&self) -> Vec<(String, McpToolPrivilege, bool)> {
        self.tool_router
            .list_all()
            .into_iter()
            .map(|t| {
                let name = t.name.to_string();
                let req = tool_privilege(&name);
                let allowed = req <= self.privilege_ceiling;
                (name, req, allowed)
            })
            .collect()
    }

    pub fn send_deck_pipe_command_sync(&self, pipe_name: &str, command_json: &str) -> String {
        if let Err(denied) = self.authorize_tool("send_deck_pipe_command") {
            return denied;
        }
        Self::exchange_pipe_frame(pipe_name, command_json)
    }

    /// Queries the read-only `"data-snapshot"` endpoint on a resident `RustJobDeckHost` (`Observe`
    /// privilege tier) so MCP clients read the shared `DataService` without `Actuate` authority.
    pub fn read_resident_data_snapshot_sync(
        &self,
        pipe_name: Option<&str>,
        data_root: Option<&str>,
        topic_mask: Option<u32>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("read_resident_data_snapshot") {
            return denied;
        }
        let resolved_pipe = match (
            pipe_name.map(str::trim).filter(|s| !s.is_empty()),
            data_root.map(str::trim).filter(|s| !s.is_empty()),
        ) {
            (Some(p), _) => p.to_string(),
            (None, Some(root)) => {
                crate::deck_pipe_server::pipe_name_for_root(std::path::Path::new(root))
            }
            (None, None) => {
                return serde_json::json!({
                    "ok": false,
                    "error": "missing pipe_name or data_root",
                })
                .to_string();
            }
        };
        let req = match topic_mask {
            Some(mask) => serde_json::json!({ "command": "data-snapshot", "topic_mask": mask }),
            None => serde_json::json!({ "command": "data-snapshot" }),
        };
        Self::exchange_pipe_frame(&resolved_pipe, &req.to_string())
    }

    /// Evaluates the Marionette per-game verb coverage matrix and default `HostAttachmentLifecycle` (`Observe`).
    pub fn inspect_marionette_matrix_sync(&self) -> String {
        if let Err(denied) = self.authorize_tool("inspect_marionette_matrix") {
            return denied;
        }
        let srv = crate::data_server::MaelstromDataServer::default();
        let reg = srv.categorized.modules();
        let matrix = crate::marionette::run(&[String::from("--marionette-matrix")], reg)
            .and_then(Result::ok)
            .unwrap_or_else(|| serde_json::json!({}));
        let lifecycle = crate::attachment_lifecycle::HostAttachmentLifecycle::new();
        let blackboard = maelstrom_core::logical_contract::LogicalBlackboard::new();
        let lc_summary = reg
            .call::<crate::attachment_lifecycle::InspectAttachmentLifecycle, _>(
                &crate::attachment_lifecycle::AttachmentLifecycleInspector,
                (&lifecycle, &blackboard),
            )
            .ok();
        serde_json::json!({
            "ok": true,
            "matrix": matrix,
            "lifecycle": lc_summary,
        })
        .to_string()
    }

    /// Inspects a Bedrock installation directory read-only via `"minecraft.client.build-drift"` (`Observe`).
    pub fn inspect_bedrock_build_drift_sync(
        &self,
        install_root: &str,
        expected_fingerprint: Option<&str>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("inspect_bedrock_build_drift") {
            return denied;
        }
        let trimmed = install_root.trim();
        if trimmed.is_empty() {
            return serde_json::json!({ "ok": false, "error": "install_root required" })
                .to_string();
        }
        let srv = crate::data_server::MaelstromDataServer::default();
        match srv
            .categorized
            .modules()
            .call::<crate::bedrock_build::InspectBedrockBuildDrift, _>(
                &crate::bedrock_build::BedrockBuildInspector,
                crate::bedrock_build::BedrockBuildDriftRequest {
                    install_root: std::path::Path::new(trimmed),
                    expected_fingerprint,
                },
            ) {
            Ok(Ok(report)) => serde_json::json!({ "ok": true, "report": report }).to_string(),
            Ok(Err(err)) => serde_json::json!({ "ok": false, "error": err }).to_string(),
            Err(call_err) => {
                serde_json::json!({ "ok": false, "error": format!("{call_err:?}") }).to_string()
            }
        }
    }

    /// Decodes Minecraft save JSON/`options.txt` inputs read-only via `"minecraft.save.world-facts"` (`Observe`).
    pub fn decode_minecraft_save_facts_sync(
        &self,
        options_text: Option<&str>,
        stats_json: Option<&str>,
        advancements_json: Option<&str>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("decode_minecraft_save_facts") {
            return denied;
        }
        let srv = crate::data_server::MaelstromDataServer::default();
        match srv
            .categorized
            .modules()
            .call::<crate::minecraft_save::DecodeMinecraftWorldFacts, _>(
                &crate::minecraft_save::MinecraftSaveDecoder,
                crate::minecraft_save::MinecraftWorldFactsRequest {
                    level_dat_bytes: None,
                    options_text,
                    stats_json,
                    advancements_json,
                },
            ) {
            Ok(Ok(report)) => {
                let observations = report.to_logical_observations(1, 0).unwrap_or_default();
                serde_json::json!({
                    "ok": true,
                    "report": report,
                    "logical_observation_count": observations.len(),
                })
                .to_string()
            }
            Ok(Err(err)) => serde_json::json!({ "ok": false, "error": err }).to_string(),
            Err(call_err) => {
                serde_json::json!({ "ok": false, "error": format!("{call_err:?}") }).to_string()
            }
        }
    }

    /// Validates a soft-coded Marionette `memory-bindings.json` profile (`Observe`).
    pub fn validate_memory_plane_profile_sync(
        &self,
        slug: Option<&str>,
        profile_json: Option<&str>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("validate_memory_plane_profile") {
            return denied;
        }
        let raw_res: Result<String, String> = if let Some(inline) = profile_json {
            Ok(inline.to_string())
        } else if let Some(ws) = slug.map(str::trim).filter(|s| !s.is_empty()) {
            if ws.contains("..") || ws.contains('/') || ws.contains('\\') {
                Err("invalid workspace slug".into())
            } else if let Some(ref gdir) = self.games_dir {
                let path = gdir.join(ws).join("memory-bindings.json");
                std::fs::read_to_string(&path)
                    .map_err(|e| format!("read '{}': {e}", path.display()))
            } else {
                Err("games_dir not configured".into())
            }
        } else {
            Err("provide slug or profile_json".into())
        };

        let raw = match raw_res {
            Ok(s) => s,
            Err(err) => return serde_json::json!({ "ok": false, "error": err }).to_string(),
        };
        let profile = match maelstrom_core::memory_plane::MemoryPlaneProfile::from_json(&raw) {
            Ok(p) => p,
            Err(err) => return serde_json::json!({ "ok": false, "error": err }).to_string(),
        };
        let srv = crate::data_server::MaelstromDataServer::default();
        let empty_mem = maelstrom_core::memory_reader::SparseMockMemory::default();
        let expected_sha = profile
            .expected_exe_sha256()
            .unwrap_or_default()
            .to_string();
        let dry_ctx = maelstrom_core::memory_plane::MemoryEvaluationContext {
            observed_image_sha256: expected_sha.clone(),
            modules: std::collections::BTreeMap::new(),
            require_verified_status: false,
            timestamp_ns: 1,
            epoch_generation: 1,
        };
        let dry_eval = srv
            .categorized
            .modules()
            .call::<maelstrom_core::memory_plane::EvaluateMemoryBindings, _>(
                &maelstrom_core::memory_plane::MemoryPlaneEvaluator,
                maelstrom_core::memory_plane::MemoryBindingsRequest {
                    profile: &profile,
                    ctx: &dry_ctx,
                    snapshot_memory: &empty_mem,
                },
            )
            .ok()
            .and_then(Result::ok);
        serde_json::json!({
            "ok": true,
            "game_id": profile.game_id,
            "pinned_exe_sha256": expected_sha,
            "binding_count": profile.bindings.len(),
            "unmapped_dryrun_refusals": dry_eval.map(|r| r.refusals.len()).unwrap_or(0),
        })
        .to_string()
    }

    fn exchange_pipe_frame(pipe_name: &str, command_json: &str) -> String {
        #[cfg(windows)]
        {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(pipe_name)
                .map_err(|e| format!("open pipe {pipe_name}: {e}"))
                .and_then(|mut p| {
                    crate::deck_pipe_server::write_frame(&mut p, command_json.as_bytes())?;
                    let resp = crate::deck_pipe_server::read_frame(&mut p)?;
                    String::from_utf8(resp).map_err(|e| format!("utf8 pipe response: {e}"))
                }) {
                Ok(resp) => resp,
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (pipe_name, command_json);
            serde_json::json!({ "ok": false, "error": "named-pipe-windows-only" }).to_string()
        }
    }
    pub fn discover_workspaces(&self) -> Vec<String> {
        let mut list = self.workspaces.clone();
        if let Some(dir) = &self.games_dir {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() && path.join("manifest.json").is_file() {
                        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                            if !list.iter().any(|w| w == name) {
                                list.push(name.to_string());
                            }
                        }
                    }
                }
            }
        }
        list.sort();
        list
    }

    pub fn read_workspace_manifest(&self, slug: &str) -> Result<AdapterManifest, String> {
        let dir = self
            .games_dir
            .as_ref()
            .ok_or_else(|| "games_dir not configured".to_string())?;
        let manifest_path = dir.join(slug).join("manifest.json");
        let raw = std::fs::read_to_string(&manifest_path)
            .map_err(|_| format!("manifest.json not found for '{slug}'"))?;
        AdapterManifest::from_json(&raw).map_err(|e| format!("{e:?}"))
    }

    pub fn inspect_workspace_sync(&self, slug: &str) -> String {
        match self.read_workspace_manifest(slug) {
            Ok(m) => {
                let resolved_skills =
                    maelstrom_core::adapter_manifest::resolve_inherited_skills(&m.inherits_skills);
                let fact_definitions = m.build_fact_definitions();
                let default_keymap_count =
                    maelstrom_core::adapter_manifest::archetype_default_keymap(
                        m.archetype.as_deref().unwrap_or(""),
                    )
                    .len();
                serde_json::json!({
                    "game_id": m.game_id,
                    "pack_revision": m.pack_revision,
                    "archetype": m.archetype,
                    "default_reversibility": format!("{:?}", m.default_reversibility),
                    "keep_out_semantics": m.keep_out_semantics,
                    "sensor_count": m.provides_data.len(),
                    "slot_count": m.skeleton_slots.len(),
                    "resolved_skills": resolved_skills,
                    "fact_definitions": fact_definitions,
                    "default_keymap_count": default_keymap_count,
                })
                .to_string()
            }
            Err(e) => serde_json::json!({ "error": format!("{e:?}") }).to_string(),
        }
    }

    pub fn leaf_dry_run_sync(&self, slug: &str, action_id: &str) -> String {
        if let Err(denied) = self.authorize_tool("leaf_dry_run") {
            return denied;
        }
        let manifest = match self.read_workspace_manifest(slug) {
            Ok(m) => m,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        let mock = std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
        let actuator = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
            mock,
            crate::safe_input_actuator::SafeActuatorConfig::default(),
        );
        let lease = maelstrom_core::capability_token::InputLeaseToken::acquire(
            1,
            "mcp-leaf-dry-run",
            0,
            5_000,
        );
        let ll = crate::ll_input_hooks::LlHookSharedState::new(0);
        let receipt = crate::leaf_executor::execute_leaf_intent(
            &manifest,
            crate::leaf_executor::LeafIntent::ManifestAction { action_id },
            1,
            &lease,
            &ll,
            &actuator,
            true,
            1,
        );
        serde_json::to_string(&receipt).unwrap_or_else(|e| format!(r#"{{"error":"{e}"}}"#))
    }

    pub fn query_replay_index_sync(
        &self,
        workspace_slug: &str,
        ach_hypothesis: Option<&str>,
    ) -> String {
        let Some(db_path) = &self.replay_db_path else {
            return serde_json::json!({ "error": "replay_db_path not configured" }).to_string();
        };
        let Ok(store) = ReplayIndexStore::open(db_path) else {
            return serde_json::json!({ "error": "failed to open replay index" }).to_string();
        };
        match store.query_by_workspace_and_hypothesis(workspace_slug, ach_hypothesis) {
            Ok(rows) => serde_json::json!({
                "count": rows.len(),
                "episodes": rows.into_iter().map(|r| serde_json::json!({
                    "episode_id": r.episode_id,
                    "outcome": r.outcome,
                    "ach_hypothesis": r.ach_hypothesis,
                    "pinned_golden": r.pinned_golden,
                })).collect::<Vec<_>>(),
            })
            .to_string(),
            Err(e) => serde_json::json!({ "error": e }).to_string(),
        }
    }

    fn load_verified_recording_provider(
        manifest_path: &str,
        recording_dir: &str,
    ) -> Result<
        (
            maelstrom_core::recording_env::RecordedEncounterProvider,
            String,
        ),
        String,
    > {
        use maelstrom_core::recording_env::{RecordedEncounterProvider, RecordingManifest};
        use std::collections::BTreeMap;
        use std::path::Path;

        let raw_bytes =
            std::fs::read(manifest_path).map_err(|e| format!("read '{manifest_path}': {e}"))?;
        let manifest_sha256 = maelstrom_core::virtual_patch::sha256_hex(&raw_bytes);
        let manifest: RecordingManifest = serde_json::from_slice(&raw_bytes)
            .map_err(|e| format!("parse '{manifest_path}': {e}"))?;
        let dir = Path::new(recording_dir);
        let mut verified_hashes = BTreeMap::new();
        for asset in &manifest.assets {
            let rel = Path::new(&asset.relative_path);
            // A rooted "\x" path is not `is_absolute` on Windows but replaces the base on join.
            if rel.is_absolute()
                || !maelstrom_core::recording_env::is_safe_relative_asset_path(&asset.relative_path)
            {
                return Err(format!(
                    "asset '{}' has unsafe relative_path '{}'",
                    asset.asset_id, asset.relative_path
                ));
            }
            let full = dir.join(rel);
            let bytes = std::fs::read(&full)
                .map_err(|e| format!("read asset '{}': {e}", asset.asset_id))?;
            verified_hashes.insert(
                asset.asset_id.clone(),
                maelstrom_core::virtual_patch::sha256_hex(&bytes),
            );
        }
        let provider = RecordedEncounterProvider::import(manifest, &verified_hashes)
            .map_err(|e| format!("import recording manifest: {e:?}"))?;
        Ok((provider, manifest_sha256))
    }

    pub fn inspect_recorded_encounter_sync(
        &self,
        manifest_path: &str,
        recording_dir: &str,
        decision_time_ms: Option<u64>,
        mode_str: &str,
    ) -> String {
        use maelstrom_core::recording_env::ReplayProviderMode;

        let mode = match mode_str {
            "pixels_only" => ReplayProviderMode::PixelsOnly,
            "ui_tree_only" => ReplayProviderMode::UiTreeOnly,
            "telemetry_only" => ReplayProviderMode::TelemetryOnly,
            "fused_all" => ReplayProviderMode::FusedAll,
            other => {
                return serde_json::json!({
                    "ok": false,
                    "error": format!("unsupported replay mode '{other}'")
                })
                .to_string();
            }
        };
        match Self::load_verified_recording_provider(manifest_path, recording_dir) {
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            Ok((provider, manifest_sha256)) => {
                let t = decision_time_ms.unwrap_or_else(|| provider.virtual_time_ms());
                match provider.observe_up_to(t, mode) {
                    Ok(obs) => serde_json::json!({
                        "ok": true,
                        "replay_namespace": provider.namespace().as_str(),
                        "physical_dispatch_allowed": false,
                        "manifest_sha256": manifest_sha256,
                        "frame_count": provider.manifest().frames.len(),
                        "decision_time_ms": t,
                        "observation": obs,
                    })
                    .to_string(),
                    Err(e) => {
                        serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string()
                    }
                }
            }
        }
    }

    pub fn index_recorded_encounter_sync(
        &self,
        manifest_path: &str,
        recording_dir: &str,
        pinned_golden: bool,
    ) -> String {
        if let Err(denied) = self.authorize_tool("index_recorded_encounter") {
            return denied;
        }
        let Some(db_path) = &self.replay_db_path else {
            return serde_json::json!({ "ok": false, "error": "replay_db_path not configured" })
                .to_string();
        };
        let (provider, manifest_sha256) =
            match Self::load_verified_recording_provider(manifest_path, recording_dir) {
                Ok(pair) => pair,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            };
        let store = match ReplayIndexStore::open(db_path) {
            Ok(s) => s,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        match store.upsert_recorded_encounter(
            &provider,
            manifest_path,
            &manifest_sha256,
            pinned_golden,
        ) {
            Ok(()) => serde_json::json!({
                "ok": true,
                "session_id": provider.manifest().session_id,
                "replay_namespace": provider.namespace().as_str(),
                "manifest_sha256": manifest_sha256,
                "pinned_golden": pinned_golden,
            })
            .to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn query_recorded_encounters_sync(
        &self,
        game_id: Option<&str>,
        build_id: Option<&str>,
        limit: usize,
    ) -> String {
        let Some(db_path) = &self.replay_db_path else {
            return serde_json::json!({ "ok": false, "error": "replay_db_path not configured" })
                .to_string();
        };
        let store = match ReplayIndexStore::open(db_path) {
            Ok(s) => s,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        match store.query_recorded_encounters(game_id, build_id, limit) {
            Ok(rows) => serde_json::json!({
                "ok": true,
                "count": rows.len(),
                "encounters": rows,
            })
            .to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    fn run_legacy_asset_cmd(&self, cmd: crate::legacy_asset_catalog::LegacyAssetCommand) -> String {
        let server = crate::data_server::MaelstromDataServer::default();
        match crate::legacy_asset_catalog::execute_legacy_asset_command(
            &cmd,
            server.categorized.modules(),
        ) {
            Ok(val) => serde_json::json!({ "ok": true, "result": val }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    /// Loads `ui_anchors.v1.json`, optionally resolving pixel rectangles onto `(frame_width, frame_height)`.
    pub fn query_legacy_ui_anchors_sync(
        &self,
        path: &str,
        frame_width: Option<u32>,
        frame_height: Option<u32>,
    ) -> String {
        let frame_size = match (frame_width, frame_height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
            (None, None) => None,
            _ => {
                return serde_json::json!({
                    "ok": false,
                    "error": "frame_width and frame_height must both be positive when provided"
                })
                .to_string();
            }
        };
        self.run_legacy_asset_cmd(crate::legacy_asset_catalog::LegacyAssetCommand::Anchors {
            path: PathBuf::from(path),
            frame_size,
        })
    }

    /// Searches `W101GoalCards.json` offline.
    pub fn query_w101_goal_cards_sync(&self, path: &str, search: Option<String>) -> String {
        self.run_legacy_asset_cmd(crate::legacy_asset_catalog::LegacyAssetCommand::Goals {
            path: PathBuf::from(path),
            search,
        })
    }

    /// Searches `wizwiki_companion.json` offline.
    pub fn query_wizwiki_creatures_sync(
        &self,
        path: &str,
        query: Option<String>,
        school: Option<String>,
        boss_only: bool,
        cheats_only: bool,
        limit: usize,
    ) -> String {
        self.run_legacy_asset_cmd(crate::legacy_asset_catalog::LegacyAssetCommand::WizWiki {
            path: PathBuf::from(path),
            filter: crate::legacy_asset_catalog::WizWikiSearchFilter {
                query,
                school,
                boss_only,
                cheats_only,
                limit,
            },
        })
    }

    /// Searches `W101FindPlacements.json` offline.
    pub fn query_w101_find_placements_sync(&self, path: &str, search: Option<String>) -> String {
        self.run_legacy_asset_cmd(
            crate::legacy_asset_catalog::LegacyAssetCommand::Placements {
                path: PathBuf::from(path),
                search,
            },
        )
    }

    /// Validates and summarizes retained `RoutineGraph` JSON files under `dir`.
    pub fn inspect_legacy_routines_sync(&self, dir: &str) -> String {
        self.run_legacy_asset_cmd(crate::legacy_asset_catalog::LegacyAssetCommand::Routines {
            dir: PathBuf::from(dir),
        })
    }

    /// Runs the offline Dueling Diego example-based observer over saved PNG frames.
    pub fn diego_observe_frames_sync(
        &self,
        pack_dir: &str,
        frames: &[String],
        threshold: Option<f64>,
    ) -> String {
        if frames.is_empty() {
            return serde_json::json!({
                "ok": false,
                "error": "diego_observe_frames requires at least one PNG frame path"
            })
            .to_string();
        }
        let server = crate::data_server::MaelstromDataServer::default();
        let cmd = crate::offline_diego_tools::DiegoCliCommand::Observe {
            pack_dir: PathBuf::from(pack_dir),
            frames: frames.iter().map(PathBuf::from).collect(),
            threshold: threshold
                .unwrap_or(maelstrom_reflex::diego_vision::DEFAULT_SIMILARITY_THRESHOLD),
        };
        match crate::offline_diego_tools::execute_diego_command(cmd, server.categorized.modules()) {
            Ok(val) => serde_json::json!({ "ok": true, "result": val }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    /// Builds and validates a schema-2 Dueling Diego recorded pack from a saved replay JSON.
    pub fn diego_build_recorded_pack_sync(
        &self,
        replay_path: &str,
        output_dir: Option<&str>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("diego_build_recorded_pack") {
            return denied;
        }
        let server = crate::data_server::MaelstromDataServer::default();
        let cmd = crate::offline_diego_tools::DiegoCliCommand::Pack {
            replay: PathBuf::from(replay_path),
            output_dir: output_dir.map(PathBuf::from),
        };
        match crate::offline_diego_tools::execute_diego_command(cmd, server.categorized.modules()) {
            Ok(val) => serde_json::json!({ "ok": true, "result": val }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn probe_wasm_adapter_sync(&self, wat_source: &str, arg: i32, fuel_budget: u64) -> String {
        if let Err(denied) = self.authorize_tool("probe_wasm_adapter") {
            return denied;
        }
        let host = match WasmAdapterHost::new(fuel_budget) {
            Ok(host) => host,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        match host.run_evaluate_tick(wat_source.as_bytes(), arg) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn validate_decision_record_sync(&self, record_json: &str) -> String {
        match serde_json::from_str::<DecisionRecord>(record_json) {
            Ok(rec) => serde_json::json!({
                "ok": true,
                "decision_id": rec.decision_id,
                "game_id": rec.game_id,
                "candidates": rec.candidates.len(),
                "evidence_chain_complete": rec.evidence_chain.as_ref().is_some_and(|c| c.is_complete()),
            })
            .to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
        }
    }

    #[cfg(feature = "w101-builtin")]
    pub fn encode_deck_sync(&self, def: DeckDefinition) -> String {
        if let Err(denied) = self.authorize_tool("encode_deck") {
            return denied;
        }
        match DeckEncoder::encode(&def) {
            Ok(encoded) => serde_json::json!({ "ok": true, "encoded": encoded }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
        }
    }

    #[cfg(feature = "w101-builtin")]
    pub fn decode_deck_sync(&self, encoded: &str) -> String {
        match DeckEncoder::decode(encoded) {
            Ok(def) => serde_json::json!({
                "ok": true,
                "normal": def.normal,
                "tc": def.tc,
                "item": def.item,
            })
            .to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
        }
    }

    pub fn build_knowledge_db_sync(
        &self,
        output_path: &std::path::Path,
        schema_path: &std::path::Path,
    ) -> String {
        if let Err(denied) = self.authorize_tool("build_knowledge_db") {
            return denied;
        }
        match build_knowledge_db(output_path, schema_path) {
            Ok(summary) => serde_json::json!({ "ok": true, "summary": summary }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn preflight_client_exe_sync(&self, exe_path: &std::path::Path) -> String {
        match crate::client_preflight::scan_file(exe_path) {
            Ok(scan) => serde_json::json!({
                "ok": scan.ok,
                "reason": scan.reason,
                "root_matches": scan.root_matches,
                "scratch_matches": scan.scratch_matches,
            })
            .to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn plan_garden_circle_sync(&self, request_json: &str) -> String {
        if let Err(denied) = self.authorize_tool("plan_garden_circle") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            use maelstrom_w101::garden_circle_builder::{
                build_garden_circle_plan, GardenCirclePlanRequest,
            };
            match serde_json::from_str::<GardenCirclePlanRequest>(request_json) {
                Ok(req) => {
                    let plan = build_garden_circle_plan(&req);
                    serde_json::json!({ "ok": true, "plan": plan }).to_string()
                }
                Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
            }
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = request_json;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use validate_build_spec" }).to_string()
        }
    }

    pub fn plan_daily_circuit_sync(&self, request_json: &str) -> String {
        if let Err(denied) = self.authorize_tool("plan_daily_circuit") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            use maelstrom_w101::daily_circuit_orchestrator::{
                DailyCircuitOrchestrator, DailyCircuitRequest,
            };
            match serde_json::from_str::<DailyCircuitRequest>(request_json) {
                Ok(req) => {
                    let plan = DailyCircuitOrchestrator::plan(&req);
                    serde_json::json!({ "ok": true, "plan": plan }).to_string()
                }
                Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
            }
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = request_json;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use evaluate_portfolio_schedule" }).to_string()
        }
    }

    pub fn evaluate_offline_game_pack_sync(&self, args: &EvaluateOfflineGamePackArgs) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_offline_game_pack") {
            return denied;
        }
        match crate::offline_game_pack::evaluate_game_pack(
            std::path::Path::new(&args.pack_path),
            std::path::Path::new(&args.session_path),
            args.expected_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(std::path::Path::new),
        ) {
            Ok(report) => serde_json::json!({ "ok": true, "report": report }).to_string(),
            Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
        }
    }

    pub fn check_offline_pack_gates_sync(&self, args: &CheckOfflinePackGatesArgs) -> String {
        if let Err(denied) = self.authorize_tool("check_offline_pack_gates") {
            return denied;
        }
        let report = crate::offline_game_pack::check_core_pack_contract_gates(
            std::path::Path::new(&args.pack_dir),
            args.expected_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(std::path::Path::new),
        );
        // `ok` is true only when no stage failed; skipped stages (G4) never count as passed.
        serde_json::json!({
            "ok": report.passed(),
            "stages": report.stages,
        })
        .to_string()
    }

    pub fn compile_macro_demonstration_sync(&self, args: &CompileMacroDemonstrationArgs) -> String {
        if let Err(denied) = self.authorize_tool("compile_macro_demonstration") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            use crate::macro_cli::{compile_macro_from_json_strings, DEFAULT_MACRO_CLI_EPSILON};
            let title = args.title.as_deref().unwrap_or("compiled-macro");
            let epsilon = args.epsilon.unwrap_or(DEFAULT_MACRO_CLI_EPSILON);
            match compile_macro_from_json_strings(
                &args.inputs_json,
                &args.telemetry_json,
                title,
                epsilon,
            ) {
                Ok(graph) => serde_json::json!({
                    "ok": true,
                    "graph": graph,
                })
                .to_string(),
                Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
            }
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    pub fn solve_potion_motion_grid_sync(&self, args: &SolvePotionMotionGridArgs) -> String {
        if let Err(denied) = self.authorize_tool("solve_potion_motion_grid") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            use maelstrom_w101::potion_motion_board::PotionMotionBoard;

            let board = match PotionMotionBoard::new(&args.board) {
                Ok(b) => b,
                Err(err) => {
                    return serde_json::json!({ "ok": false, "error": err.to_string() })
                        .to_string();
                }
            };
            let allow_wrapping = args.allow_wrapping.unwrap_or(false);
            let limit = args.limit.unwrap_or(5);
            let proposals = board.find_best_moves(allow_wrapping, limit, args.max_displacement);
            let max_disp_i32 = args
                .max_displacement
                .map(|d| i32::try_from(d).unwrap_or(i32::MAX));
            let best_move = match board.find_best_move(allow_wrapping, max_disp_i32, None) {
                Ok(m) => m,
                Err(err) => {
                    return serde_json::json!({ "ok": false, "error": err.to_string() })
                        .to_string();
                }
            };
            // The refill search takes no limit, so a longer slide than the caller allows is withheld.
            let refill_move = if allow_wrapping {
                board.find_refill_move(None).filter(|m| {
                    args.max_displacement
                        .is_none_or(|limit| m.displacement.unsigned_abs() as usize <= limit)
                })
            } else {
                None
            };
            serde_json::json!({
                "ok": true,
                "best_moves": proposals,
                "total_candidates": proposals.len(),
                "allow_wrapping": allow_wrapping,
                "best_move": best_move,
                "refill_move": refill_move,
            })
            .to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    pub fn evaluate_combat_turn_sync(&self, args: &EvaluateCombatTurnArgs) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_combat_turn") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            use maelstrom_w101::combat_turn_evaluator::{
                CombatCardCandidate, CombatPips, CombatTurnEvaluator, CombatantState, MagicSchool,
                SpellCardType,
            };
            let school = match args.school.to_ascii_lowercase().as_str() {
                "fire" => MagicSchool::Fire,
                "ice" => MagicSchool::Ice,
                "storm" => MagicSchool::Storm,
                "myth" => MagicSchool::Myth,
                "life" => MagicSchool::Life,
                "death" => MagicSchool::Death,
                _ => MagicSchool::Balance,
            };
            let eval = CombatTurnEvaluator::new(school, 1.0);
            let pips = CombatPips::new(args.pips, 0, 0);
            let mut card = CombatCardCandidate::new(
                0,
                args.card_name.clone(),
                school,
                args.card_pip_cost,
                SpellCardType::DamageSingle,
            );
            card.base_damage = args.card_base_damage as f64;
            let mut player = CombatantState::new(0, "Wizard", school, args.player_hp as f64);
            player.max_health = args.player_max_hp.max(1) as f64;
            let enemy = CombatantState::new(1, "Enemy", school, args.enemy_hp as f64);
            let decision = eval.evaluate_turn(&pips, &[card], &player, &[enemy]);
            serde_json::json!({ "ok": true, "decision": format!("{decision:?}") }).to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = args;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use mpck_invoke_wasm" }).to_string()
        }
    }

    pub fn query_knowledge_db_sync(
        &self,
        db_path: &std::path::Path,
        search_term: Option<&str>,
    ) -> String {
        let conn = match rusqlite::Connection::open(db_path) {
            Ok(c) => c,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string()
            }
        };
        let term = format!("%{}%", search_term.unwrap_or(""));
        let mut stmt = match conn.prepare(
            "SELECT entity_id, domain_id, kind, display_name FROM entities WHERE display_name LIKE ?1 ORDER BY entity_id LIMIT 50",
        ) {
            Ok(s) => s,
            Err(e) => return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
        };
        let rows: Vec<serde_json::Value> = match stmt.query_map([term], |r| {
            Ok(serde_json::json!({
                "entity_id": r.get::<_, String>(0)?,
                "domain_id": r.get::<_, String>(1)?,
                "kind": r.get::<_, String>(2)?,
                "display_name": r.get::<_, String>(3)?,
            }))
        }) {
            Ok(mapped) => mapped.filter_map(Result::ok).collect(),
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string()
            }
        };
        serde_json::json!({ "ok": true, "entities": rows }).to_string()
    }

    pub fn autofill_skeleton_sync(
        &self,
        trace_json: &str,
        knowledge_json: Option<&str>,
        knowledge_db_path: Option<&str>,
        min_occurrences: usize,
    ) -> String {
        if let Err(denied) = self.authorize_tool("autofill_skeleton") {
            return denied;
        }
        let root_val: serde_json::Value = match serde_json::from_str(trace_json) {
            Ok(v) => v,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": format!("unreadable trace: {e}") })
                    .to_string()
            }
        };
        let game_id = root_val
            .get("gameId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let pack_rev = root_val
            .get("packRevision")
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let db_index = match knowledge_db_path.filter(|s| !s.trim().is_empty()) {
            Some(p) => {
                match build_knowledge_revision_index(std::path::Path::new(p), game_id, pack_rev) {
                    Ok(idx) => Some(idx),
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            None => None,
        };

        let patch = match maelstrom_core::skeleton_autofill::build_autofill_patch_from_json(
            trace_json,
            knowledge_json,
            db_index.as_ref(),
            min_occurrences,
        ) {
            Ok(p) => p,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string()
            }
        };

        let patch_set =
            match maelstrom_core::skeleton_autofill::stage_autofill_as_virtual_patch_set(&patch) {
                Ok(ps) => ps,
                Err(e) => {
                    return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                        .to_string()
                }
            };

        serde_json::json!({
            "ok": true,
            "patch": patch,
            "patch_set_digest": patch_set.patch_set_digest,
            "staged_file": patch_set.hunks.first().map(|h| h.file_path.as_str()).unwrap_or(""),
        })
        .to_string()
    }

    pub fn onboard_attach_plan_sync(&self, args: &OnboardAttachPlanArgs) -> String {
        if let Err(denied) = self.authorize_tool("onboard_attach_plan") {
            return denied;
        }
        let mode = match args.mode.as_deref() {
            Some(m) => match maelstrom_core::onboard_packet::OnboardPermissionMode::parse_str(m) {
                Ok(parsed) => parsed,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            None => maelstrom_core::onboard_packet::OnboardPermissionMode::Observe,
        };
        let profile = match args.profile.as_deref() {
            Some(p) => match maelstrom_core::onboard_packet::OnboardRunProfile::parse_str(p) {
                Ok(parsed) => parsed,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            None => maelstrom_core::onboard_packet::OnboardRunProfile::DryRun,
        };
        let pkt = maelstrom_core::onboard_packet::AttachPacket {
            slug: args.slug.clone(),
            hwnd: args.hwnd,
            process_name: args.process_name.clone(),
            mode,
            profile,
            record_path: args.record_path.clone(),
            expected_build_fingerprint: None,
            expected_image_sha256: None,
        };
        let probe = crate::client_probe::WindowsClientProcessProbe;
        let report = crate::onboard_attach::evaluate_attach_packet(
            self.games_dir.as_deref(),
            &pkt,
            false,
            &probe,
            args.demo_trace_json.as_deref(),
            args.knowledge_db_path.as_deref().map(std::path::Path::new),
            false,
        );
        let ok = report.disposition
            != maelstrom_core::onboard_packet::OnboardTerminalDisposition::HardBlock;
        serde_json::json!({ "ok": ok, "report": report }).to_string()
    }

    pub fn evaluate_function_request_sync(&self, args: &EvaluateFunctionRequestArgs) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_function_request") {
            return denied;
        }
        let manifest = match self.read_workspace_manifest(&args.slug) {
            Ok(m) => m,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        let env: maelstrom_core::operation_envelope::OperationEnvelopeV1<
            maelstrom_core::operation_envelope::TypedFunctionRequest,
        > = match serde_json::from_str(&args.envelope_json) {
            Ok(parsed) => parsed,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": format!("invalid envelope: {e}") })
                    .to_string()
            }
        };
        let mut ctx = maelstrom_core::operation_envelope::FactEvaluationContext {
            modal_flags: args.modal_flags.unwrap_or(0),
            ..Default::default()
        };
        if let Some(ref rmap) = args.ratios {
            for (k, v) in rmap {
                ctx.ratios.insert(k.clone(), *v);
            }
        }
        if let Some(ref tmap) = args.texts {
            for (k, v) in tmap {
                ctx.texts.insert(k.clone(), v.clone());
            }
        }
        let mut router = maelstrom_core::operation_envelope::FunctionRequestRouter::new(16);
        let receipt = router.resolve(&env, &manifest, &ctx, None);
        serde_json::json!({ "ok": true, "receipt": receipt }).to_string()
    }

    pub fn plc_rung_dryrun_sync(&self, args: &PlcRungDryRunArgs) -> String {
        if let Err(denied) = self.authorize_tool("plc_rung_dryrun") {
            return denied;
        }
        let rungs: Vec<maelstrom_core::ladder_logic::LadderRung> =
            match serde_json::from_str(&args.rungs_json) {
                Ok(r) => r,
                Err(e) => {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("invalid rungs_json: {e}")
                    })
                    .to_string()
                }
            };
        let mut tags = std::collections::BTreeMap::new();
        if let Some(ref tmap) = args.tags {
            for (k, v) in tmap {
                tags.insert(k.clone(), *v);
            }
        }
        let report = maelstrom_core::plc_watchdog_supervisor::dry_run_rungs_against_tags(
            &rungs,
            &tags,
            args.delta_time_ms.unwrap_or(50.0),
        );
        serde_json::json!({ "ok": true, "report": report }).to_string()
    }

    pub fn query_evidence_chains_sync(
        &self,
        workspace_slug: &str,
        decision_id: Option<&str>,
        episode_id: Option<&str>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("query_evidence_chains") {
            return denied;
        }
        let Some(ref db_path) = self.replay_db_path else {
            return serde_json::json!({ "ok": false, "error": "replay_db_path not bound" })
                .to_string();
        };
        let store = match ReplayIndexStore::open(db_path) {
            Ok(s) => s,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        let chains = match store.query_evidence_chain(workspace_slug, decision_id) {
            Ok(c) => c,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        let shadow_bookmarks = match store.query_shadow_bookmarks(workspace_slug, episode_id) {
            Ok(b) => b,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        serde_json::json!({
            "ok": true,
            "workspace_slug": workspace_slug,
            "evidence_chains": chains,
            "shadow_bookmarks": shadow_bookmarks,
        })
        .to_string()
    }

    pub fn run_sandbox_soak_sync(&self, total_ticks: u64) -> String {
        if let Err(denied) = self.authorize_tool("run_sandbox_soak") {
            return denied;
        }
        let cfg = crate::soak_harness::SandboxGremlinConfig {
            total_ticks: total_ticks.clamp(1, 50_000),
            ..crate::soak_harness::SandboxGremlinConfig::default()
        };
        match crate::soak_harness::run_sandbox_soak_with_gremlins(&cfg, None) {
            Ok(report) => serde_json::json!({ "ok": report.passed, "report": report }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn mpck_inspect_sync(&self, path: &str) -> String {
        if let Err(denied) = self.authorize_tool("mpck_inspect") {
            return denied;
        }
        match crate::mpck_tools::mpck_inspect_file(std::path::Path::new(path)) {
            Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn mpck_verify_sync(&self, path: &str) -> String {
        if let Err(denied) = self.authorize_tool("mpck_verify") {
            return denied;
        }
        let allowed = vec![
            String::from("skeleton_read"),
            String::from("fact_publish"),
            String::from("propose_only"),
        ];
        match crate::mpck_tools::mpck_verify_file(std::path::Path::new(path), &allowed) {
            Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn mpck_diff_sync(&self, left_path: &str, right_path: &str) -> String {
        if let Err(denied) = self.authorize_tool("mpck_diff") {
            return denied;
        }
        match crate::mpck_tools::mpck_diff_files(
            std::path::Path::new(left_path),
            std::path::Path::new(right_path),
        ) {
            Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn mpck_pack_workspace_sync(&self, args: &MpckPackWorkspaceArgs) -> String {
        if let Err(denied) = self.authorize_tool("mpck_pack_workspace") {
            return denied;
        }
        let Some(ref games_dir) = self.games_dir else {
            return serde_json::json!({ "ok": false, "error": "games_dir not bound" }).to_string();
        };
        let spec = crate::mpck_tools::WorkspaceMpckCompileSpec {
            pack_id: format!("{}-cartridge", args.slug),
            decision_records_jsonl_path: args.decision_records_jsonl_path.clone(),
            audit_log_path: args.audit_log_path.clone(),
            ..Default::default()
        };
        match crate::mpck_tools::compile_workspace_to_mpck_file(
            games_dir,
            &args.slug,
            &spec,
            std::path::Path::new(&args.output_path),
        ) {
            Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn mpck_convert_si_sync(&self, args: &MpckConvertSiArgs) -> String {
        if let Err(denied) = self.authorize_tool("mpck_convert_si") {
            return denied;
        }
        let game_id = args.game_id.as_deref().unwrap_or("dodge");
        let pol = maelstrom_core::mpck_si_bridge::SiConversionPolicy {
            pack_id: format!("{game_id}-si-v3"),
            game_id: game_id.to_string(),
            pack_revision: String::from("0.1.0-si-conv"),
            archetype: String::from("3d-action"),
            external_weights_rel_path: format!("sidecars/{game_id}.si_b1"),
            weights_license_spdx: String::from("Apache-2.0"),
            requested_capabilities: vec![String::from("skeleton_read")],
            host_granted_capabilities: vec![
                String::from("skeleton_read"),
                String::from("fact_publish"),
                String::from("propose_only"),
            ],
            keep_out_semantics: vec![String::from("volume_change")],
            created_at_utc: String::from("2026-12-01T00:00:00Z"),
        };
        match crate::mpck_tools::mpck_convert_si_file(
            std::path::Path::new(&args.si_path),
            std::path::Path::new(&args.output_path),
            &pol,
        ) {
            Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn mpck_verify_sidecars_sync(
        &self,
        mpck_path: &str,
        sidecar_root: &str,
        fuel_budget: u64,
    ) -> String {
        if let Err(denied) = self.authorize_tool("mpck_verify_sidecars") {
            return denied;
        }
        match crate::mpck_tools::mpck_preflight_external_sidecars(
            std::path::Path::new(mpck_path),
            std::path::Path::new(sidecar_root),
            fuel_budget,
        ) {
            Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn repro_redact_text_sync(&self, text: &str) -> String {
        if let Err(denied) = self.authorize_tool("repro_redact_text") {
            return denied;
        }
        let (redacted_text, redactions) = maelstrom_core::repro_bundle::redact_sensitive_text(text);
        serde_json::json!({
            "ok": true,
            "redacted_text": redacted_text,
            "redactions": redactions,
        })
        .to_string()
    }

    pub fn replay_purge_expired_sync(&self, now_ms: u64, ttl_ms: u64) -> String {
        if let Err(denied) = self.authorize_tool("replay_purge_expired") {
            return denied;
        }
        let Some(db_path) = &self.replay_db_path else {
            return serde_json::json!({ "ok": false, "error": "replay_db_path not configured" })
                .to_string();
        };
        match ReplayIndexStore::open(db_path)
            .and_then(|store| store.purge_expired_episodes(now_ms, ttl_ms))
        {
            Ok(purged) => serde_json::json!({ "ok": true, "purged": purged }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn run_dst_fault_simulation_sync(&self, seed: u64, virtual_ticks: u32) -> String {
        if let Err(denied) = self.authorize_tool("run_dst_fault_simulation") {
            return denied;
        }
        let report = crate::soak_harness::run_dst_fault_simulation(seed, virtual_ticks);
        serde_json::json!({ "ok": report.passed, "report": report }).to_string()
    }

    pub fn run_multi_game_dst_sync(&self, seed: u64, ticks_per_game: u32) -> String {
        if let Err(denied) = self.authorize_tool("run_multi_game_dst") {
            return denied;
        }
        match crate::soak_harness::run_closed_loop_multi_game_dst(seed, ticks_per_game) {
            Ok(report) => serde_json::json!({ "ok": report.passed, "report": report }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn check_client_build_status_sync(
        &self,
        install_root: &str,
        reviewed_exe_sha256: &str,
        exe_relative_path: Option<&str>,
        baseline_path: Option<&str>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("check_client_build_status") {
            return denied;
        }
        if install_root.trim().is_empty() {
            return serde_json::json!({ "ok": false, "error": "install_root required" })
                .to_string();
        }
        match crate::client_build::read_build_status(
            std::path::Path::new(install_root),
            exe_relative_path.filter(|path| !path.trim().is_empty()),
            reviewed_exe_sha256,
            baseline_path
                .filter(|path| !path.trim().is_empty())
                .map(std::path::Path::new),
        ) {
            Ok(report) => serde_json::json!({ "ok": true, "classification": report }).to_string(),
            Err(error) => serde_json::json!({ "ok": false, "error": error }).to_string(),
        }
    }

    pub fn evaluate_conformal_drift_sync(
        &self,
        calibration_residuals: &[f64],
        live_residuals: &[f64],
        alpha: f64,
        ph_delta: f64,
        ph_lambda: f64,
    ) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_conformal_drift") {
            return denied;
        }
        let report = maelstrom_core::conformal_drift::evaluate_conformal_drift(
            calibration_residuals,
            live_residuals,
            alpha,
            ph_delta,
            ph_lambda,
        );
        serde_json::json!({ "ok": true, "report": report }).to_string()
    }

    pub fn evaluate_replay_scorecard_sync(
        &self,
        report_json: &str,
        min_labeled_cases: usize,
        min_labeled_coverage: f64,
        min_accuracy: f64,
    ) -> String {
        self.evaluate_replay_scorecard_with_baseline_sync(
            report_json,
            None,
            min_labeled_cases,
            min_labeled_coverage,
            min_accuracy,
        )
    }

    pub fn evaluate_replay_scorecard_with_baseline_sync(
        &self,
        report_json: &str,
        baseline_report_json: Option<&str>,
        min_labeled_cases: usize,
        min_labeled_coverage: f64,
        min_accuracy: f64,
    ) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_replay_scorecard") {
            return denied;
        }
        let thresholds = maelstrom_core::replay_scorecard::ReplayScorecardThresholds {
            min_labeled_cases,
            min_labeled_coverage,
            min_accuracy,
        };
        match maelstrom_core::replay_scorecard::score_replay_report_json(report_json, thresholds) {
            Ok(scorecard) => {
                if let Some(base_raw) = baseline_report_json {
                    match maelstrom_core::replay_scorecard::score_replay_report_json(
                        base_raw, thresholds,
                    ) {
                        Ok(base) => {
                            let comparison =
                                maelstrom_core::replay_scorecard::compare_scorecard_reports(
                                    &base, &scorecard,
                                );
                            serde_json::json!({
                                "ok": true,
                                "scorecard": scorecard,
                                "comparison": comparison,
                            })
                            .to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                } else {
                    serde_json::json!({ "ok": true, "scorecard": scorecard }).to_string()
                }
            }
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn evaluate_anytime_budget_sync(
        &self,
        total_budget_us: u32,
        baseline_us: u32,
        stages_json: &str,
    ) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_anytime_budget") {
            return denied;
        }
        let mut budget = maelstrom_core::anytime_budget::AnytimeTickBudget::new(total_budget_us);
        budget.commit_safe_baseline(baseline_us);
        if let Ok(serde_json::Value::Array(stages)) = serde_json::from_str(stages_json) {
            for st in stages {
                let id = st
                    .get("stage_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("stage");
                let est = st
                    .get("estimated_p99_us")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1_000) as u32;
                let act = st
                    .get("actual_us")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(est as u64) as u32;
                let _ = budget.evaluate_stage(id, est, act);
            }
        }
        serde_json::json!({ "ok": true, "budget": budget }).to_string()
    }

    pub fn evaluate_multiview_hardflow_sync(
        &self,
        views_json: &str,
        min_distinct_views: usize,
        proposed_action: &str,
        admissible_actions: &[String],
        safe_fallback: Option<&str>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_multiview_hardflow") {
            return denied;
        }
        let views: Vec<maelstrom_core::multiview_agreement::SensorViewObservation> =
            serde_json::from_str(views_json).unwrap_or_default();
        let mv = maelstrom_core::multiview_agreement::evaluate_multiview_agreement(
            &views,
            min_distinct_views,
        );
        let mut policy = maelstrom_core::permission_floor::PermissionPolicy::default();
        let _ = policy.add_rule_str("allow * *");
        let proj = maelstrom_core::multiview_agreement::project_proposal_to_admissible_action(
            proposed_action,
            admissible_actions,
            safe_fallback,
            &policy,
            &maelstrom_core::permission_floor::PermissionActor::Human,
        );
        serde_json::json!({
            "ok": true,
            "multiview": mv,
            "projection": proj,
        })
        .to_string()
    }

    pub fn inspect_hardware_autoscale_sync(&self) -> String {
        if let Err(denied) = self.authorize_tool("inspect_hardware_autoscale") {
            return denied;
        }
        let (hardware, autoscale_plan) = crate::hardware_probe::probe_host_autoscale_plan();
        serde_json::json!({
            "ok": true,
            "hardware": hardware,
            "autoscale_plan": autoscale_plan,
        })
        .to_string()
    }

    pub fn export_episode_timeline_sync(&self, workspace_slug: &str, episode_id: &str) -> String {
        if let Err(denied) = self.authorize_tool("export_episode_timeline") {
            return denied;
        }
        let Some(db_path) = &self.replay_db_path else {
            return serde_json::json!({ "ok": false, "error": "replay_db_path not configured" })
                .to_string();
        };
        match ReplayIndexStore::open(db_path)
            .and_then(|store| store.export_episode_timeline_jsonl(workspace_slug, episode_id))
        {
            Ok(jsonl) => serde_json::json!({ "ok": true, "timeline_jsonl": jsonl }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn validate_build_spec_sync(
        &self,
        build_spec_json: &str,
        bound_capabilities_json: Option<&str>,
    ) -> String {
        if let Err(denied) = self.authorize_tool("validate_build_spec") {
            return denied;
        }
        let spec: maelstrom_core::universal_goal::BuildSpec = match serde_json::from_str(
            build_spec_json,
        ) {
            Ok(s) => s,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": format!("invalid build_spec_json: {e}") }).to_string();
            }
        };
        let bound: Vec<String> = match bound_capabilities_json {
            Some(raw) if !raw.trim().is_empty() => match serde_json::from_str(raw) {
                Ok(v) => v,
                Err(e) => {
                    return serde_json::json!({ "ok": false, "error": format!("invalid bound_capabilities_json: {e}") }).to_string();
                }
            },
            _ => Vec::new(),
        };
        let report = spec.validate(&bound);
        serde_json::json!({ "ok": report.ok, "report": report }).to_string()
    }

    pub fn evaluate_portfolio_schedule_sync(
        &self,
        candidates_json: &str,
        context_json: &str,
    ) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_portfolio_schedule") {
            return denied;
        }
        let candidates: Vec<maelstrom_core::universal_goal::PortfolioCandidate> =
            match serde_json::from_str(candidates_json) {
                Ok(c) => c,
                Err(e) => {
                    return serde_json::json!({ "ok": false, "error": format!("invalid candidates_json: {e}") }).to_string();
                }
            };
        let ctx: maelstrom_core::universal_goal::PortfolioEvalContext = match serde_json::from_str(
            context_json,
        ) {
            Ok(c) => c,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": format!("invalid context_json: {e}") }).to_string();
            }
        };
        let eval = maelstrom_core::universal_goal::WorkspacePortfolioScheduler::evaluate(
            &candidates,
            &ctx,
        );
        serde_json::json!({ "ok": true, "evaluation": eval }).to_string()
    }

    pub fn mpck_invoke_wasm_sync(
        &self,
        mpck_path: &str,
        workspace_dir: &str,
        blob_id: &str,
        payload: &str,
        fuel_budget: u64,
    ) -> String {
        if let Err(denied) = self.authorize_tool("mpck_invoke_wasm") {
            return denied;
        }
        match crate::mpck_tools::mpck_invoke_wasm_sidecar(
            std::path::Path::new(mpck_path),
            std::path::Path::new(workspace_dir),
            blob_id,
            payload.as_bytes(),
            fuel_budget,
        ) {
            Ok(out) => serde_json::json!({
                "ok": true,
                "blob_id": blob_id,
                "output": String::from_utf8_lossy(&out),
            })
            .to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }

    pub fn evaluate_target_tracking_replay_sync(
        &self,
        samples_json: &str,
        target_class_id: usize,
    ) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_target_tracking_replay") {
            return denied;
        }
        let parsed: serde_json::Value = match serde_json::from_str(samples_json) {
            Ok(v) => v,
            Err(e) => {
                return serde_json::json!({
                    "ok": false,
                    "error": format!("invalid samples_json: {e}")
                })
                .to_string()
            }
        };
        let Some(arr) = parsed.as_array() else {
            return serde_json::json!({
                "ok": false,
                "error": "samples_json must be a JSON array"
            })
            .to_string();
        };
        let mut samples = Vec::with_capacity(arr.len());
        for item in arr {
            let dt_s = item
                .get("dt_s")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0 / 60.0);
            let latency_s = item
                .get("capture_to_input_latency_s")
                .and_then(|v| v.as_f64())
                .unwrap_or(2.0 / 60.0);
            let tx = item.get("truth_x").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let ty = item.get("truth_y").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let dets = item
                .get("detections")
                .and_then(|v| v.as_array())
                .map(|d_arr| {
                    d_arr
                        .iter()
                        .map(|d| maelstrom_reflex::onnx_detector::UiDetectionBox {
                            class_id: d.get("class_id").and_then(|v| v.as_u64()).unwrap_or(0)
                                as usize,
                            cx: d.get("cx").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                            cy: d.get("cy").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                            width: d.get("width").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                            height: d.get("height").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                            confidence: d.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.0)
                                as f32,
                        })
                        .collect()
                })
                .unwrap_or_default();
            samples.push(maelstrom_reflex::TrackingReplaySample {
                dt_s,
                capture_to_input_latency_s: latency_s,
                truth_at_actuation: (tx, ty),
                detections: dets,
            });
        }
        let rep = maelstrom_reflex::evaluate_tracking_replay(
            &samples,
            target_class_id,
            maelstrom_reflex::ByteTrackConfig::default(),
        );
        serde_json::json!({
            "ok": true,
            "total_frames": rep.total_frames,
            "raw_drop_frames": rep.raw_drop_frames,
            "kalman_drop_frames": rep.kalman_drop_frames,
            "raw_rmse": rep.raw_rmse,
            "kalman_rmse": rep.kalman_rmse,
        })
        .to_string()
    }

    /// Evaluates 2D entity bounding-box corridor overlaps via [`maelstrom_core::pack_store::RStarSpatialIndex`]
    /// and optionally reads an existing `redb` [`maelstrom_core::pack_store::PackStore`] key.
    pub fn query_spatial_corridor_sync(&self, args: &QuerySpatialCorridorArgs) -> String {
        if let Err(denied) = self.authorize_tool("query_spatial_corridor") {
            return denied;
        }
        let entities: Vec<maelstrom_core::pack_store::IndexedEntity> =
            if args.entities_json.trim().is_empty() {
                Vec::new()
            } else {
                let Ok(val) = serde_json::from_str::<serde_json::Value>(&args.entities_json) else {
                    return serde_json::json!({ "ok": false, "error": "invalid entities_json" })
                        .to_string();
                };
                let Some(arr) = val.as_array() else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "entities_json must be a JSON array"
                    })
                    .to_string();
                };
                arr.iter()
                    .filter_map(|item| {
                        Some(maelstrom_core::pack_store::IndexedEntity {
                            id: item.get("id")?.as_str()?.to_string(),
                            x: item.get("x")?.as_f64()?,
                            y: item.get("y")?.as_f64()?,
                            radius: item.get("radius").and_then(|v| v.as_f64()).unwrap_or(0.0),
                        })
                    })
                    .collect()
            };
        let index = maelstrom_core::pack_store::RStarSpatialIndex::bulk_load(entities);
        let hits: Vec<serde_json::Value> = index
            .query_corridor(args.min_x, args.min_y, args.max_x, args.max_y)
            .into_iter()
            .map(|e| {
                serde_json::json!({
                    "id": e.id,
                    "x": e.x,
                    "y": e.y,
                    "radius": e.radius,
                })
            })
            .collect();
        let stored_pack = match (&args.redb_path, &args.pack_key) {
            (Some(p), Some(k)) if std::path::Path::new(p).is_file() => {
                match maelstrom_core::pack_store::PackStore::open(p).and_then(|s| s.get_json(k)) {
                    Ok(val) => val,
                    Err(e) => {
                        return serde_json::json!({ "ok": false, "error": e }).to_string();
                    }
                }
            }
            _ => None,
        };
        serde_json::json!({
            "ok": true,
            "indexed_count": index.len(),
            "hit_count": hits.len(),
            "hits": hits,
            "stored_pack": stored_pack,
        })
        .to_string()
    }

    /// Runs [`maelstrom_reflex::inventory_lock_vision::inspect_inventory_lock_badges`] on a saved
    /// or inline BGRA frame.
    pub fn inspect_inventory_locks_sync(&self, args: &InspectInventoryLocksArgs) -> String {
        if let Err(denied) = self.authorize_tool("inspect_inventory_locks") {
            return denied;
        }
        let bgra: Vec<u8> = if let Some(ref bytes) = args.bgra_bytes {
            bytes.clone()
        } else if let Some(ref path) = args.bgra_path {
            if path.trim().is_empty() {
                return serde_json::json!({ "ok": false, "error": "bgra_path or bgra_bytes required" })
                    .to_string();
            }
            match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    return serde_json::json!({ "ok": false, "error": format!("read '{path}': {e}") })
                        .to_string()
                }
            }
        } else {
            return serde_json::json!({ "ok": false, "error": "bgra_path or bgra_bytes required" })
                .to_string();
        };
        let rects: Vec<(f32, f32, f32, f32)> = args
            .badge_rects
            .iter()
            .map(|r| (r[0], r[1], r[2], r[3]))
            .collect();
        let obs = maelstrom_reflex::inventory_lock_vision::inspect_inventory_lock_badges(
            &bgra,
            args.width,
            args.height,
            &rects,
        );
        let items: Vec<serde_json::Value> = obs
            .into_iter()
            .map(|o| {
                serde_json::json!({
                    "slot_index": o.slot_index,
                    "is_locked": o.is_locked,
                    "gold_ratio": o.gold_ratio,
                    "mean_luma": o.mean_luma,
                })
            })
            .collect();
        serde_json::json!({
            "ok": true,
            "count": items.len(),
            "observations": items,
        })
        .to_string()
    }

    /// Evaluates one deterministic offline [`maelstrom_reflex::reflex_coordinator::ReflexCoordinator`]
    /// cycle over a synthetic BGRA frame without touching OS capture or input.
    pub fn evaluate_reflex_cycle_sync(&self, args: &EvaluateReflexCycleArgs) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_reflex_cycle") {
            return denied;
        }
        let width = args.width.unwrap_or(320).clamp(64, 1920);
        let height = args.height.unwrap_or(180).clamp(64, 1080);
        let cfg = maelstrom_reflex::reflex_coordinator::ReflexCoordinatorConfig {
            viewport_width: width,
            viewport_height: height,
            ..Default::default()
        };
        let mut coord = maelstrom_reflex::reflex_coordinator::ReflexCoordinator::new(cfg);
        let px = args.fill_bgra.unwrap_or([32, 48, 64, 255]);
        let mut frame = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for _ in 0..(width * height) {
            frame.extend_from_slice(&px);
        }
        let now_ms = args.now_ms.unwrap_or(100.0);
        let _ = coord.push_raw_frame(
            (now_ms.max(0.0) * 1_000.0) as u64,
            width,
            height,
            maelstrom_reflex::pane_subscription::PixelFormat::Bgra8,
            &frame,
        );
        if let Some([nx, ny]) = args.click_norm {
            let _ = coord.queue_normalized_click(
                maelstrom_core::viewport_grid::NormalizedPoint::new_clamped(nx, ny),
                1,
                None,
            );
        }
        let out = coord.step_cycle(now_ms, args.is_focused.unwrap_or(true), false, true);
        serde_json::json!({
            "ok": true,
            "supervisor_state": format!("{:?}", out.supervisor_state),
            "in_combat": out.in_combat,
            "is_loading": out.is_loading,
            "is_quiet": out.is_quiet,
            "events_emitted": out.events.len(),
        })
        .to_string()
    }

    /// Distills recorded Wizard101 walkthrough samples via
    /// [`maelstrom_w101::demonstration_pack_distiller::distill_demonstration`].
    pub fn w101_distill_demonstration_sync(&self, request_json: &str) -> String {
        if let Err(denied) = self.authorize_tool("w101_distill_demonstration") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            let req: maelstrom_w101::demonstration_pack_distiller::DemonstrationDistillRequest =
                match serde_json::from_str(request_json) {
                    Ok(r) => r,
                    Err(e) => {
                        return serde_json::json!({ "ok": false, "error": format!("invalid request_json: {e}") })
                            .to_string()
                    }
                };
            let pack = maelstrom_w101::world_topology_pack::WorldTopologyPack::w101_default();
            let outcome =
                maelstrom_w101::demonstration_pack_distiller::distill_demonstration(pack, &req);
            serde_json::json!({
                "ok": true,
                "session_name": outcome.session_name,
                "anchors_distilled": outcome.anchors_distilled,
                "portal_links_distilled": outcome.portal_links_distilled,
                "synthesized_cards": outcome.synthesized_cards.len(),
            })
            .to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = request_json;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    /// Plans Wizard101 gear upgrades and native item-lock cleanup via
    /// [`maelstrom_w101::inventory_manager::InventoryManager::plan_cleanup`].
    pub fn w101_plan_inventory_cleanup_sync(&self, request_json: &str) -> String {
        if let Err(denied) = self.authorize_tool("w101_plan_inventory_cleanup") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            let snap: maelstrom_w101::inventory_manager::InventorySnapshot =
                match serde_json::from_str(request_json) {
                    Ok(s) => s,
                    Err(e) => {
                        return serde_json::json!({ "ok": false, "error": format!("invalid request_json: {e}") })
                            .to_string()
                    }
                };
            let mgr = maelstrom_w101::inventory_manager::InventoryManager::default();
            let plan = mgr.plan_cleanup(&snap);
            serde_json::json!({ "ok": true, "plan": plan }).to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = request_json;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    /// Evaluates a JSON fishing step via [`maelstrom_w101::minigame_and_fishing_bridge::evaluate_fishing_step`].
    pub fn w101_minigame_fishing_bridge_sync(&self, request_json: &str) -> String {
        if let Err(denied) = self.authorize_tool("w101_minigame_fishing_bridge") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            let req: maelstrom_w101::minigame_and_fishing_bridge::FishingStepRequest =
                match serde_json::from_str(request_json) {
                    Ok(r) => r,
                    Err(e) => {
                        return serde_json::json!({ "ok": false, "error": format!("invalid request_json: {e}") })
                            .to_string()
                    }
                };
            let decision = maelstrom_w101::minigame_and_fishing_bridge::evaluate_fishing_step(&req);
            serde_json::json!({ "ok": true, "decision": decision }).to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = request_json;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    /// Plans one epoch-fenced Wizard101 navigation leg via
    /// [`maelstrom_w101::navigation_conductor::NavigationConductor::plan_next_leg`].
    pub fn w101_plan_navigation_leg_sync(&self, request_json: &str) -> String {
        if let Err(denied) = self.authorize_tool("w101_plan_navigation_leg") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            let req: maelstrom_w101::navigation_conductor::NavigationLegRequest =
                match serde_json::from_str(request_json) {
                    Ok(r) => r,
                    Err(e) => {
                        return serde_json::json!({ "ok": false, "error": format!("invalid request_json: {e}") })
                            .to_string()
                    }
                };
            let pack = maelstrom_w101::world_topology_pack::WorldTopologyPack::w101_default();
            let leg = maelstrom_w101::navigation_conductor::NavigationConductor::plan_next_leg(
                &pack, &req,
            );
            serde_json::json!({ "ok": true, "leg": leg }).to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = request_json;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    /// Evaluates one stateless Wizard101 quest/combat/dungeon autopilot tick via
    /// [`maelstrom_w101::quest_combat_autopilot::AutopilotOrchestrator::evaluate_tick`].
    pub fn w101_evaluate_autopilot_tick_sync(&self, request_json: &str) -> String {
        if let Err(denied) = self.authorize_tool("w101_evaluate_autopilot_tick") {
            return denied;
        }
        #[cfg(feature = "w101-builtin")]
        {
            let req: maelstrom_w101::quest_combat_autopilot::AutopilotTickRequest =
                match serde_json::from_str(request_json) {
                    Ok(r) => r,
                    Err(e) => {
                        return serde_json::json!({ "ok": false, "error": format!("invalid request_json: {e}") })
                            .to_string()
                    }
                };
            let knowledge =
                maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack::w101_default();
            let topology = maelstrom_w101::world_topology_pack::WorldTopologyPack::w101_default();
            let decision =
                maelstrom_w101::quest_combat_autopilot::AutopilotOrchestrator::evaluate_tick(
                    &req, &knowledge, &topology,
                );
            serde_json::json!({ "ok": true, "decision": decision }).to_string()
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = request_json;
            serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" }).to_string()
        }
    }

    /// Loads and validates a [`maelstrom_core::native_lexicon::GameLexiconPack`], invokes
    /// [`maelstrom_core::native_lexicon::InspectLexiconPack`] via `MasterRegistry`, instantiates
    /// [`maelstrom_core::native_lexicon::ShadowEcsWorld`], and optionally runs an `EcsQuery`.
    /// Offline dry run of the decide stage: the same path the host tick takes (lexicon mounts →
    /// soft-path tags → `SkeletonLadderProgram::scan`), on readings the caller supplies.
    pub fn scan_skeleton_ladder_sync(&self, args: &ScanSkeletonLadderArgs) -> String {
        use maelstrom_core::logical_contract::{
            AttachmentPlane, LogicalKey, LogicalValue, Observation,
        };
        use maelstrom_core::native_lexicon::{GameLexiconPack, ShadowEcsWorld};
        use maelstrom_core::skeleton_ladder::SkeletonLadderProgram;

        if let Err(denied) = self.authorize_tool("scan_skeleton_ladder") {
            return denied;
        }
        let fail = |e: String| serde_json::json!({ "ok": false, "error": e }).to_string();
        let base = self
            .games_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("games"));
        let lex_path = base.join(&args.slug).join("lexicon.json");
        let Ok(raw) = std::fs::read_to_string(&lex_path) else {
            return fail(format!("unable to read {}", lex_path.display()));
        };
        let mut world =
            match GameLexiconPack::from_json(&raw).and_then(|p| ShadowEcsWorld::from_pack(&p)) {
                Ok(w) => w,
                Err(e) => return fail(e),
            };
        let mut program = match SkeletonLadderProgram::from_json(&args.program_json) {
            Ok(p) => p,
            Err(e) => return fail(e),
        };
        // One instant for every reading, so all are fresh for the single scan.
        const AT_NS: u64 = 1_000_000_000;
        let mut mounted = Vec::new();
        for r in &args.readings {
            let value = match &r.value {
                serde_json::Value::Bool(b) => LogicalValue::Bool(*b),
                serde_json::Value::Number(n) => match n.as_f64() {
                    Some(f) => LogicalValue::Float(f),
                    None => return fail(format!("reading '{}': not a finite number", r.key)),
                },
                serde_json::Value::String(s) => LogicalValue::Text(s.clone()),
                serde_json::Value::Array(a) if a.len() == 3 => {
                    let c: Vec<f64> = a.iter().filter_map(|v| v.as_f64()).collect();
                    match c[..] {
                        [x, y, z] => LogicalValue::Vec3([x, y, z]),
                        _ => return fail(format!("reading '{}': vec3 needs 3 numbers", r.key)),
                    }
                }
                _ => return fail(format!("reading '{}': unsupported value", r.key)),
            };
            let plane = match r.plane.as_deref() {
                None | Some("surface") => AttachmentPlane::Surface,
                Some("process") => AttachmentPlane::Process,
                Some(other) => return fail(format!("reading '{}': plane '{other}'", r.key)),
            };
            let key = match LogicalKey::new(&r.key) {
                Ok(k) => k,
                Err(e) => return fail(e),
            };
            let obs = Observation {
                key,
                value,
                timestamp_ns: AT_NS,
                plane,
                source: "mcp.scan_skeleton_ladder".into(),
                epoch_generation: 1,
            };
            match world.ingest_observation(&obs) {
                Ok(n) => mounted.push(serde_json::json!({ "key": r.key, "nodes": n })),
                Err(e) => return fail(e),
            }
        }
        let mut tags = maelstrom_core::tag_db::TagDatabase::new();
        tags.sync_skeleton_tags(world.project_path_tags(AT_NS, AT_NS));
        let report = program.scan(&tags, 0.0);
        let skeleton_tags: std::collections::BTreeMap<&String, &f64> = tags
            .raw_tags()
            .iter()
            .filter(|(n, _)| maelstrom_core::native_lexicon::is_skeleton_tag_name(n))
            .collect();
        serde_json::json!({
            "ok": true,
            "workspace": args.slug,
            "program_id": program.program_id,
            "mounted": mounted,
            "tags": skeleton_tags,
            "report": report,
        })
        .to_string()
    }

    pub fn inspect_shadow_ecs_skeleton_sync(&self, args: &InspectShadowEcsSkeletonArgs) -> String {
        use maelstrom_core::native_lexicon::{
            EcsQuery, GameLexiconPack, InspectLexiconPack, NativeLabel, NativeLexiconInspector,
            ShadowEcsWorld,
        };

        if let Err(denied) = self.authorize_tool("inspect_shadow_ecs_skeleton") {
            return denied;
        }

        let (raw_lexicon, manifest_opt) = if let Some(inline) = args
            .lexicon_json
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            (inline.to_string(), None)
        } else if let Some(slug) = args.slug.as_deref().filter(|s| !s.trim().is_empty()) {
            let base = self
                .games_dir
                .clone()
                .unwrap_or_else(|| PathBuf::from("games"));
            let lex_path = base.join(slug).join("lexicon.json");
            let Ok(raw) = std::fs::read_to_string(&lex_path) else {
                return serde_json::json!({
                    "ok": false,
                    "error": format!("unable to read {}", lex_path.display())
                })
                .to_string();
            };
            let manifest = self.read_workspace_manifest(slug).ok();
            (raw, manifest)
        } else {
            return serde_json::json!({
                "ok": false,
                "error": "provide slug or lexicon_json"
            })
            .to_string();
        };

        let mut master = maelstrom_core::data_service::MasterRegistry::default();
        if let Err(e) = master.register(maelstrom_core::module_registries::STACK) {
            return serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string();
        }
        let inspector = NativeLexiconInspector;
        let summary = match master.call::<InspectLexiconPack, _>(&inspector, &raw_lexicon) {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string()
            }
        };

        let pack = match GameLexiconPack::from_json(&raw_lexicon) {
            Ok(p) => p,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        if let Some(manifest) = &manifest_opt {
            if let Err(e) = pack.validate_against_manifest(manifest) {
                return serde_json::json!({ "ok": false, "error": e }).to_string();
            }
        }
        let mut world = match ShadowEcsWorld::from_pack(&pack) {
            Ok(w) => w,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        if let Some(arch) = args
            .spawn_archetype
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            if let Err(e) = world.spawn_archetype(arch, "mcp0") {
                return serde_json::json!({ "ok": false, "error": e }).to_string();
            }
        }
        let matched_paths: Vec<String> = if let Some(comp_raw) = args
            .query_component
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            let label = match NativeLabel::parse(comp_raw) {
                Ok(l) => l,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            };
            world
                .query(&EcsQuery::new().with(label))
                .into_iter()
                .map(|n| n.path.clone())
                .collect()
        } else {
            Vec::new()
        };

        serde_json::json!({
            "ok": true,
            "summary": summary,
            "live_entity_count": world.entity_count(),
            "matched_paths": matched_paths,
            "telemetry_projection": world.project_telemetry(false),
        })
        .to_string()
    }

    /// Cold-path 3-layer VLM Set-of-Mark (`[A#]`) BGRA preview via
    /// [`maelstrom_core::vlm_som_compositor::ComposeVlmSomPreview`].
    pub fn compose_vlm_som_preview_sync(&self, args: &ComposeVlmSomPreviewArgs) -> String {
        use maelstrom_core::native_lexicon::{GameLexiconPack, MacroPhase, ShadowEcsWorld};
        use maelstrom_core::vlm_som_compositor::{
            ComposeVlmSomPreview, DiagnosticSomProvider, VlmSomComposeRequest,
        };

        if let Err(denied) = self.authorize_tool("compose_vlm_som_preview") {
            return denied;
        }
        let slug = args.slug.trim();
        if slug.is_empty() {
            return serde_json::json!({ "ok": false, "error": "slug is required" }).to_string();
        }
        let base = self
            .games_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("games"));
        let Ok(raw) = std::fs::read_to_string(base.join(slug).join("lexicon.json")) else {
            return serde_json::json!({
                "ok": false,
                "error": format!("unable to read games/{slug}/lexicon.json")
            })
            .to_string();
        };
        let pack = match GameLexiconPack::from_json(&raw) {
            Ok(p) => p,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        let mut world = match ShadowEcsWorld::from_pack(&pack) {
            Ok(w) => w,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        world.macro_phase = MacroPhase::ActiveExploration;
        let affordances = world.synthesize_affordances();
        let w = args.width.unwrap_or(320).clamp(64, 4096);
        let h = args.height.unwrap_or(120).clamp(24, 4096);
        let bgra = vec![0u8; w * h * 4];

        let mut master = maelstrom_core::data_service::MasterRegistry::default();
        if let Err(e) = master.register(maelstrom_core::module_registries::STACK) {
            return serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string();
        }
        let provider = DiagnosticSomProvider;
        let req = VlmSomComposeRequest {
            width: w,
            height: h,
            src_bgra: &bgra,
            world: &world,
            affordances: &affordances,
        };
        match master.call::<ComposeVlmSomPreview, _>(&provider, req) {
            Ok(Ok(summary)) => serde_json::json!({
                "ok": true,
                "summary": summary,
                "affordances": affordances,
            })
            .to_string(),
            Ok(Err(e)) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string(),
        }
    }

    /// Runs [`maelstrom_core::engine_profiler::ProfileEngineWorkspace`] and audits seeded
    /// [`maelstrom_core::external_prior::ExternalPrior`]s via `AuditExternalPriors`.
    pub fn profile_engine_workspace_sync(&self, args: &ProfileEngineWorkspaceArgs) -> String {
        use maelstrom_core::engine_profiler::{
            EngineProfileRequest, ProfileEngineWorkspace, WorkspaceEngineProfiler,
        };
        use maelstrom_core::external_prior::{
            AuditExternalPriors, ExternalPriorAuditor, ExternalPriorStore,
        };

        if let Err(denied) = self.authorize_tool("profile_engine_workspace") {
            return denied;
        }
        let ws = args.workspace_id.trim();
        if ws.is_empty() {
            return serde_json::json!({ "ok": false, "error": "workspace_id is required" })
                .to_string();
        }
        let entry_refs: Vec<&str> = args.entries.iter().map(String::as_str).collect();
        let cfg_buf: Vec<(&str, &str)> = args
            .config_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|body| vec![("config.ini", body)])
            .unwrap_or_default();
        let zero_sha = "0000000000000000000000000000000000000000000000000000000000000000";

        let mut master = maelstrom_core::data_service::MasterRegistry::default();
        if let Err(e) = master.register(maelstrom_core::module_registries::STACK) {
            return serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string();
        }
        let profiler = WorkspaceEngineProfiler;
        let report = match master.call::<ProfileEngineWorkspace, _>(
            &profiler,
            EngineProfileRequest {
                workspace_id: ws,
                entries: &entry_refs,
                config_texts: &cfg_buf,
                has_memory_bindings: args.has_memory_bindings.unwrap_or(false),
                build_sha256: zero_sha,
            },
        ) {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string()
            }
        };

        let mut store = ExternalPriorStore::new();
        for p in &report.seeded_priors {
            let _ = store.insert(p.clone());
        }
        let auditor = ExternalPriorAuditor;
        let prior_audit = match master.call::<AuditExternalPriors, _>(&auditor, &store) {
            Ok(sum) => sum,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string()
            }
        };

        serde_json::json!({
            "ok": true,
            "report": report,
            "prior_audit": prior_audit,
        })
        .to_string()
    }

    /// Evaluates `PROP-MC-ACHIEVEMENT-OPERATIONS-01` Slices A–D offline (`Observe` privilege).
    pub fn evaluate_mc_achievement_corpus_sync(
        &self,
        args: &EvaluateMcAchievementCorpusArgs,
    ) -> String {
        if let Err(denied) = self.authorize_tool("evaluate_mc_achievement_corpus") {
            return denied;
        }
        let resolved_path = match args
            .corpus_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(p) => PathBuf::from(p),
            None => self
                .games_dir
                .as_ref()
                .and_then(|g| g.parent())
                .map(|root| root.join("workspaces/minecraft-achievements/corpus_manifest.json"))
                .unwrap_or_else(|| {
                    PathBuf::from("workspaces/minecraft-achievements/corpus_manifest.json")
                }),
        };
        let manifest =
            match crate::mc_achievement_ops::load_and_validate_corpus_file(&resolved_path) {
                Ok(m) => m,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            };
        let eval = match crate::mc_achievement_ops::tune_and_verify_holdout(
            &manifest,
            r#"{"schema_version": 1}"#,
        ) {
            Ok(ev) => ev,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };
        serde_json::json!({
            "ok": true,
            "workspace_id": manifest.workspace_id,
            "recipe_count": manifest.recipes.len(),
            "calibration_entries_used": eval.calibration_entries_used,
            "held_out_entries_evaluated": eval.held_out_entries_evaluated,
            "tuned_min_toast_contrast": eval.tuned_min_toast_contrast,
            "candidate_hunks": eval.candidate_patch.hunks.len(),
            "scorecard_status": eval.scorecard.status,
            "holdout_verdicts": eval.holdout_verdicts,
        })
        .to_string()
    }

    /// Queries `PROP-RESIDENT-RUNTIME-01` collector fact catalog or lock-free SQLite WAL (`Observe`).
    pub fn query_resident_data_plane_sync(&self, args: &QueryResidentDataPlaneArgs) -> String {
        if let Err(denied) = self.authorize_tool("query_resident_data_plane") {
            return denied;
        }
        match args.verb.trim() {
            "catalog" => {
                let mut plane = crate::resident_data_plane::ResidentDataPlane::default();
                let slugs: Vec<String> = match args
                    .slug
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(s) => vec![s.to_string()],
                    None => self.discover_workspaces(),
                };
                for slug in &slugs {
                    if let Ok(manifest) = self.read_workspace_manifest(slug) {
                        plane.seed_catalog_from_manifest(
                            &manifest,
                            &format!("workspace:{slug}"),
                            args.window_attached.unwrap_or(false),
                        );
                    }
                }
                let facts = plane.catalog(None);
                serde_json::json!({
                    "ok": true,
                    "verb": "catalog",
                    "fact_count": facts.len(),
                    "facts": facts,
                })
                .to_string()
            }
            "wal-topics-latest" | "wal-topics-since" => {
                let Some(root) = args
                    .data_root
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "data_root is required for wal-topics-latest / wal-topics-since"
                    })
                    .to_string();
                };
                let cmd = if args.verb.trim() == "wal-topics-latest" {
                    "topics-latest"
                } else {
                    "topics-since"
                };
                match crate::resident_data_plane::query_resident_wal_readonly(
                    std::path::Path::new(root),
                    cmd,
                    args.topic.as_deref(),
                    args.after_seq,
                ) {
                    Ok(v) => v.to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "roi-perturbation-self-check" => {
                match maelstrom_reflex::roi_perturbation::run_synthetic_perturbation_suite() {
                    Ok(rep) => serde_json::json!({
                        "ok": true,
                        "verb": "roi-perturbation-self-check",
                        "min_mask_iou": rep.min_mask_iou,
                        "max_hdr_tonemap_channel_delta": rep.max_hdr_tonemap_channel_delta,
                        "textured_stuck_class": format!("{:?}", rep.textured_stuck_class),
                        "flat_fog_class": format!("{:?}", rep.flat_fog_class),
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            other => serde_json::json!({
                "ok": false,
                "error": format!("unsupported verb '{other}'; expected catalog, wal-topics-latest, wal-topics-since, or roi-perturbation-self-check")
            })
            .to_string(),
        }
    }

    /// Queries [`maelstrom_core::achievement_constellation::InspectAchievementConstellation`] (`Observe`),
    /// optionally scoring supplied `qualification_receipt_<slug>.json` files into a stateful ledger view.
    pub fn inspect_achievement_constellation_sync(
        &self,
        args: &InspectAchievementConstellationArgs,
    ) -> String {
        use maelstrom_core::achievement_constellation::{
            AchievementConstellationLedger, ConstellationInspector, ConstellationQuery,
            InspectAchievementConstellation, UnlockTier,
        };
        if let Err(denied) = self.authorize_tool("inspect_achievement_constellation") {
            return denied;
        }
        let ws = args
            .workspace_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("minecraft")
            .to_string();
        let limit = args.limit.unwrap_or(8).clamp(1, 32);

        if !args.qualification_receipt_paths.is_empty() {
            let mut ledger = match AchievementConstellationLedger::canonical() {
                Ok(l) => l,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            };
            let in_world = args.in_world_hud_confirmed.unwrap_or(false);
            let mut credited_nodes: Vec<serde_json::Value> = Vec::new();
            for raw_path in &args.qualification_receipt_paths {
                let text = match std::fs::read_to_string(raw_path) {
                    Ok(t) => t,
                    Err(e) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("read receipt '{raw_path}': {e}")
                        })
                        .to_string()
                    }
                };
                let val: serde_json::Value = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(e) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("parse receipt '{raw_path}': {e}")
                        })
                        .to_string()
                    }
                };
                match ledger.ingest_pack_qualification_json(&val, in_world) {
                    Ok(items) => {
                        for (node_id, tier) in items {
                            credited_nodes.push(serde_json::json!({
                                "receipt_path": raw_path,
                                "node_id": node_id,
                                "tier": tier,
                            }));
                        }
                    }
                    Err(e) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("ingest receipt '{raw_path}': {e}")
                        })
                        .to_string()
                    }
                }
            }
            let summary = ledger.summarize();
            let frontier =
                ledger.recommend_frontier_for_workspace(&ws, UnlockTier::LiveUnlocked, limit);
            return serde_json::json!({
                "ok": true,
                "workspace_id": ws,
                "in_world_hud_confirmed": in_world,
                "credited_nodes": credited_nodes,
                "summary": summary,
                "recommended_frontier": frontier,
            })
            .to_string();
        }

        let mut master = maelstrom_core::data_service::MasterRegistry::default();
        if let Err(e) = master.register(maelstrom_core::module_registries::STACK) {
            return serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string();
        }
        let inspector = ConstellationInspector;
        match master.call::<InspectAchievementConstellation, _>(
            &inspector,
            ConstellationQuery {
                workspace_id: ws.clone(),
                limit,
            },
        ) {
            Ok(Ok((summary, frontier))) => serde_json::json!({
                "ok": true,
                "workspace_id": ws,
                "summary": summary,
                "recommended_frontier": frontier,
            })
            .to_string(),
            Ok(Err(e)) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string(),
        }
    }
}

/// Maximum single JSON-RPC stdio line accepted by [`MaelstromMcpServer::serve_stdio`] (`4 MiB`).
const MAX_MCP_STDIO_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Parsed CLI configuration for `maelstrom-runner --serve-mcp ...`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServeMcpArgs {
    /// Privilege ceiling for the stdio MCP session (defaults to [`McpToolPrivilege::Observe`]).
    pub privilege: McpToolPrivilege,
    /// Optional workspace pack root directory (`--games-dir <DIR>`).
    pub games_dir: Option<PathBuf>,
    /// Optional SQLite WAL replay index path (`--replay-db <PATH>`).
    pub replay_db: Option<PathBuf>,
    /// Explicit workspace slugs (`--workspace <SLUG>`, repeatable).
    pub workspaces: Vec<String>,
}

/// Strictly parses `maelstrom-runner --serve-mcp [--privilege observe|propose|actuate] [--games-dir DIR] [--replay-db PATH] [--workspace SLUG]...`.
///
/// Refuses leading arguments, unknown/duplicate/valueless flags, and extra positional arguments
/// so privilege ceilings are never silently misconfigured.
pub fn parse_serve_mcp_args(args: &[String]) -> Result<ServeMcpArgs, String> {
    if args.first().map(String::as_str) != Some("--serve-mcp") {
        return Err(String::from("--serve-mcp must be the first argument"));
    }
    let mut privilege: Option<McpToolPrivilege> = None;
    let mut games_dir: Option<PathBuf> = None;
    let mut replay_db: Option<PathBuf> = None;
    let mut workspaces = Vec::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--privilege" => {
                if privilege.is_some() {
                    return Err(String::from("duplicate --privilege argument"));
                }
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| String::from("--privilege requires observe|propose|actuate"))?;
                let parsed = match val.as_str() {
                    "observe" => McpToolPrivilege::Observe,
                    "propose" => McpToolPrivilege::Propose,
                    "actuate" => McpToolPrivilege::Actuate,
                    other => {
                        return Err(format!(
                            "invalid --privilege '{other}' (expected observe, propose, or actuate)"
                        ));
                    }
                };
                privilege = Some(parsed);
                i += 2;
            }
            "--games-dir" => {
                if games_dir.is_some() {
                    return Err(String::from("duplicate --games-dir argument"));
                }
                let val = args
                    .get(i + 1)
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| String::from("--games-dir requires a directory path"))?;
                games_dir = Some(PathBuf::from(val));
                i += 2;
            }
            "--replay-db" => {
                if replay_db.is_some() {
                    return Err(String::from("duplicate --replay-db argument"));
                }
                let val = args
                    .get(i + 1)
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| String::from("--replay-db requires a file path"))?;
                replay_db = Some(PathBuf::from(val));
                i += 2;
            }
            "--workspace" => {
                let val = args
                    .get(i + 1)
                    .filter(|v| !v.starts_with("--") && !v.trim().is_empty())
                    .ok_or_else(|| String::from("--workspace requires a slug"))?;
                workspaces.push(val.clone());
                i += 2;
            }
            other => {
                return Err(format!("unexpected argument '{other}' for --serve-mcp"));
            }
        }
    }
    Ok(ServeMcpArgs {
        privilege: privilege.unwrap_or(McpToolPrivilege::Observe),
        games_dir,
        replay_db,
        workspaces,
    })
}

fn poll_ready<F: std::future::Future<Output = String>>(fut: F) -> Result<String, (i64, String)> {
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let mut fut = std::pin::pin!(fut);
    match fut.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(out) => Ok(out),
        std::task::Poll::Pending => Err((
            -32603,
            String::from("MCP tool future unexpectedly yielded Pending"),
        )),
    }
}

fn parse_tool_params<T: serde::de::DeserializeOwned>(
    arguments: serde_json::Value,
) -> Result<T, (i64, String)> {
    let obj = match arguments {
        serde_json::Value::Null => serde_json::Value::Object(serde_json::Map::new()),
        other => other,
    };
    serde_json::from_value(obj).map_err(|err| (-32602, format!("invalid tool arguments: {err}")))
}

impl MaelstromMcpServer {
    /// Dispatches one MCP `tools/call` invocation by name against the registered `#[tool]`
    /// handlers on this server, preserving privilege ceilings and parameter schemas.
    pub fn dispatch_tool_json(
        &self,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<String, (i64, String)> {
        macro_rules! call_param {
            ($method:ident) => {
                poll_ready(self.$method(Parameters(parse_tool_params(arguments)?)))
            };
        }
        match name {
            "list_workspaces" => poll_ready(self.list_workspaces()),
            "inspect_workspace" => call_param!(inspect_workspace),
            "query_replay_index" => call_param!(query_replay_index),
            "diagnose_watchdog" => call_param!(diagnose_watchdog),
            "probe_wasm_adapter" => call_param!(probe_wasm_adapter),
            "validate_decision_record" => call_param!(validate_decision_record),
            "encode_deck" => call_param!(encode_deck),
            "decode_deck" => call_param!(decode_deck),
            "build_knowledge_db" => call_param!(build_knowledge_db),
            "preflight_client_exe" => call_param!(preflight_client_exe),
            "plan_garden_circle" => call_param!(plan_garden_circle),
            "plan_daily_circuit" => call_param!(plan_daily_circuit),
            "check_os_capabilities" => poll_ready(self.check_os_capabilities()),
            "compile_macro_demonstration" => call_param!(compile_macro_demonstration),
            "evaluate_offline_game_pack" => call_param!(evaluate_offline_game_pack),
            "check_offline_pack_gates" => call_param!(check_offline_pack_gates),
            "solve_potion_motion_grid" => call_param!(solve_potion_motion_grid),
            "evaluate_combat_turn" => call_param!(evaluate_combat_turn),
            "query_knowledge_db" => call_param!(query_knowledge_db),
            "inspect_desktop_windows" => call_param!(inspect_desktop_windows),
            "leaf_dry_run" => call_param!(leaf_dry_run),
            "verify_user_install" => call_param!(verify_user_install),
            "probe_audio_cue" => call_param!(probe_audio_cue),
            "send_deck_pipe_command" => call_param!(send_deck_pipe_command),
            "validate_adapter_manifest" => call_param!(validate_adapter_manifest),
            "evaluate_adapter_sensors" => call_param!(evaluate_adapter_sensors),
            "w101_pet_dance_exit_eval" => call_param!(w101_pet_dance_exit_eval),
            "w101_scoped_hook_dryrun" => call_param!(w101_scoped_hook_dryrun),
            "w101_gardening_status" => poll_ready(self.w101_gardening_status()),
            "w101_fishing_step" => call_param!(w101_fishing_step),
            "w101_decode_pose" => call_param!(w101_decode_pose),
            "w101_decode_zone" => call_param!(w101_decode_zone),
            "w101_decode_duel" => call_param!(w101_decode_duel),
            "leaf_execute_sequence_dry_run" => call_param!(leaf_execute_sequence_dry_run),
            "autofill_skeleton" => call_param!(autofill_skeleton),
            "onboard_attach_plan" => call_param!(onboard_attach_plan),
            "evaluate_function_request" => call_param!(evaluate_function_request),
            "plc_rung_dryrun" => call_param!(plc_rung_dryrun),
            "query_evidence_chains" => call_param!(query_evidence_chains),
            "run_sandbox_soak" => call_param!(run_sandbox_soak),
            "mpck_inspect" => call_param!(mpck_inspect),
            "mpck_verify" => call_param!(mpck_verify),
            "mpck_diff" => call_param!(mpck_diff),
            "mpck_pack_workspace" => call_param!(mpck_pack_workspace),
            "mpck_convert_si" => call_param!(mpck_convert_si),
            "mpck_verify_sidecars" => call_param!(mpck_verify_sidecars),
            "check_client_build_status" => call_param!(check_client_build_status),
            "evaluate_target_tracking_replay" => call_param!(evaluate_target_tracking_replay),
            "repro_redact_text" => call_param!(repro_redact_text),
            "replay_purge_expired" => call_param!(replay_purge_expired),
            "run_dst_fault_simulation" => call_param!(run_dst_fault_simulation),
            "run_multi_game_dst" => call_param!(run_multi_game_dst),
            "evaluate_conformal_drift" => call_param!(evaluate_conformal_drift),
            "evaluate_replay_scorecard" => call_param!(evaluate_replay_scorecard),
            "evaluate_anytime_budget" => call_param!(evaluate_anytime_budget),
            "evaluate_multiview_hardflow" => call_param!(evaluate_multiview_hardflow),
            "inspect_hardware_autoscale" => poll_ready(self.inspect_hardware_autoscale()),
            "export_episode_timeline" => call_param!(export_episode_timeline),
            "validate_build_spec" => call_param!(validate_build_spec),
            "evaluate_portfolio_schedule" => call_param!(evaluate_portfolio_schedule),
            "mpck_invoke_wasm" => call_param!(mpck_invoke_wasm),
            "inspect_recorded_encounter" => call_param!(inspect_recorded_encounter),
            "index_recorded_encounter" => call_param!(index_recorded_encounter),
            "query_recorded_encounters" => call_param!(query_recorded_encounters),
            "query_legacy_ui_anchors" => call_param!(query_legacy_ui_anchors),
            "query_w101_goal_cards" => call_param!(query_w101_goal_cards),
            "query_wizwiki_creatures" => call_param!(query_wizwiki_creatures),
            "query_w101_find_placements" => call_param!(query_w101_find_placements),
            "inspect_legacy_routines" => call_param!(inspect_legacy_routines),
            "diego_observe_frames" => call_param!(diego_observe_frames),
            "diego_build_recorded_pack" => call_param!(diego_build_recorded_pack),
            "query_spatial_corridor" => call_param!(query_spatial_corridor),
            "inspect_inventory_locks" => call_param!(inspect_inventory_locks),
            "evaluate_reflex_cycle" => call_param!(evaluate_reflex_cycle),
            "w101_distill_demonstration" => call_param!(w101_distill_demonstration),
            "w101_plan_inventory_cleanup" => call_param!(w101_plan_inventory_cleanup),
            "w101_minigame_fishing_bridge" => call_param!(w101_minigame_fishing_bridge),
            "w101_plan_navigation_leg" => call_param!(w101_plan_navigation_leg),
            "w101_evaluate_autopilot_tick" => call_param!(w101_evaluate_autopilot_tick),
            "read_resident_data_snapshot" => call_param!(read_resident_data_snapshot),
            "inspect_marionette_matrix" => poll_ready(self.inspect_marionette_matrix()),
            "inspect_bedrock_build_drift" => call_param!(inspect_bedrock_build_drift),
            "decode_minecraft_save_facts" => call_param!(decode_minecraft_save_facts),
            "validate_memory_plane_profile" => call_param!(validate_memory_plane_profile),
            "inspect_shadow_ecs_skeleton" => call_param!(inspect_shadow_ecs_skeleton),
            "scan_skeleton_ladder" => call_param!(scan_skeleton_ladder),
            "compose_vlm_som_preview" => call_param!(compose_vlm_som_preview),
            "profile_engine_workspace" => call_param!(profile_engine_workspace),
            "evaluate_mc_achievement_corpus" => call_param!(evaluate_mc_achievement_corpus),
            "query_resident_data_plane" => call_param!(query_resident_data_plane),
            "inspect_achievement_constellation" => call_param!(inspect_achievement_constellation),
            "system_introspect" => poll_ready(self.system_introspect()),
            _ => Err((-32602, format!("Unknown tool: '{name}'"))),
        }
    }

    /// Handles one parsed MCP JSON-RPC 2.0 request or notification value.
    ///
    /// Returns `None` for notifications (messages without an `id`), matching JSON-RPC 2.0.
    pub fn handle_jsonrpc_value(&self, request: &serde_json::Value) -> Option<serde_json::Value> {
        let Some(obj) = request.as_object() else {
            return Some(serde_json::json!({
                "jsonrpc": "2.0",
                "id": serde_json::Value::Null,
                "error": { "code": -32600, "message": "Invalid Request: expected JSON object" }
            }));
        };
        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(serde_json::Value::as_str) else {
            return id.map(|req_id| {
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": { "code": -32600, "message": "Invalid Request: missing string method" }
                })
            });
        };
        let params = obj
            .get("params")
            .cloned()
            .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));

        if method == "notifications/initialized"
            || (method.starts_with("notifications/") && id.is_none())
        {
            return None;
        }
        let req_id = id?;

        match method {
            "initialize" => {
                let protocol = params
                    .get("protocolVersion")
                    .and_then(serde_json::Value::as_str)
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or("2024-11-05");
                Some(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "protocolVersion": protocol,
                        "capabilities": { "tools": {} },
                        "serverInfo": {
                            "name": "maelstrom-mcp-server",
                            "version": env!("CARGO_PKG_VERSION"),
                        },
                    },
                }))
            }
            "ping" => Some(serde_json::json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {},
            })),
            "tools/list" => {
                let tools: Vec<serde_json::Value> = self
                    .tool_router
                    .list_all()
                    .into_iter()
                    .map(|tool| {
                        serde_json::to_value(tool)
                            .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()))
                    })
                    .collect();
                Some(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": { "tools": tools },
                }))
            }
            "tools/call" => {
                let Some(tool_name) = params.get("name").and_then(serde_json::Value::as_str) else {
                    return Some(serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32602, "message": "tools/call requires params.name" },
                    }));
                };
                let tool_args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
                match self.dispatch_tool_json(tool_name, tool_args) {
                    Ok(text) => {
                        let is_error = serde_json::from_str::<serde_json::Value>(&text)
                            .ok()
                            .is_some_and(|v| {
                                v.get("ok") == Some(&serde_json::Value::Bool(false))
                                    || v.get("error").is_some()
                            });
                        Some(serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "result": {
                                "content": [{ "type": "text", "text": text }],
                                "isError": is_error,
                            },
                        }))
                    }
                    Err((code, message)) => Some(serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": code, "message": message },
                    })),
                }
            }
            _ => Some(serde_json::json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Method not found: '{method}'") },
            })),
        }
    }

    /// Parses and handles one raw newline-delimited JSON-RPC 2.0 stdio message.
    pub fn handle_jsonrpc_line(&self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.len() > MAX_MCP_STDIO_LINE_BYTES {
            return Some(
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": serde_json::Value::Null,
                    "error": {
                        "code": -32600,
                        "message": format!("Request exceeds {MAX_MCP_STDIO_LINE_BYTES} byte limit"),
                    },
                })
                .to_string(),
            );
        }
        match serde_json::from_str::<serde_json::Value>(trimmed) {
            Ok(req) => self.handle_jsonrpc_value(&req).map(|resp| resp.to_string()),
            Err(err) => Some(
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": serde_json::Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {err}") },
                })
                .to_string(),
            ),
        }
    }

    /// Runs the line-delimited JSON-RPC 2.0 MCP stdio server over arbitrary buffered streams.
    pub fn serve_stdio<R: std::io::BufRead, W: std::io::Write>(
        &self,
        mut reader: R,
        mut writer: W,
    ) -> std::io::Result<()> {
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader.read_line(&mut line)?;
            if read == 0 {
                break;
            }
            if let Some(reply) = self.handle_jsonrpc_line(&line) {
                writer.write_all(reply.as_bytes())?;
                writer.write_all(b"\n")?;
                writer.flush()?;
            }
        }
        Ok(())
    }

    /// Serves the MCP JSON-RPC 2.0 protocol over this process's stdin and stdout until EOF.
    pub fn serve_process_stdio(&self) -> std::io::Result<()> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        self.serve_stdio(stdin.lock(), stdout.lock())
    }
}

#[tool_handler]
impl ServerHandler for MaelstromMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::repro_bundle::{EpisodeOutcome, EpisodeProvenanceHeader};

    #[test]
    fn rmcp_native_server_wires_workspace_registry_and_replay_index() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let games_dir = tmp.path().join("games");
        std::fs::create_dir_all(games_dir.join("minecraft")).unwrap();
        std::fs::write(
            games_dir.join("minecraft").join("manifest.json"),
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","archetype":"3d-action"}"#,
        )
        .unwrap();

        let db_path = tmp.path().join("index.sqlite");
        let store = ReplayIndexStore::open(&db_path).unwrap();
        store
            .upsert_episode(
                "minecraft",
                &EpisodeProvenanceHeader {
                    episode_id: "ep_42".into(),
                    pack_version: "0.2.0".into(),
                    game_build: "1.21".into(),
                    lighting_regime: "day".into(),
                    p99_latency_ms: 22.0,
                    outcome: EpisodeOutcome::Snag,
                    bytes: 1024,
                    last_accessed_ms: 5000,
                    pinned_golden: true,
                },
                Some("H1_snag"),
            )
            .unwrap();

        let server = MaelstromMcpServer::with_paths(vec![], Some(games_dir), Some(db_path));
        assert!(server.get_info().capabilities.tools.is_some());
        assert_eq!(server.tool_router.list_all().len(), 92);
        assert!(server
            .check_client_build_status_sync("", "abc123", None, None)
            .contains("install_root required"));

        let trk_resp = server.evaluate_target_tracking_replay_sync(
            r#"[{"dt_s":0.0166,"capture_to_input_latency_s":0.033,"truth_x":0.22,"truth_y":0.50,"detections":[{"class_id":1,"cx":0.20,"cy":0.50,"width":0.08,"height":0.08,"confidence":0.90}]},{"dt_s":0.0166,"capture_to_input_latency_s":0.033,"truth_x":0.24,"truth_y":0.50,"detections":[{"class_id":1,"cx":0.22,"cy":0.50,"width":0.08,"height":0.08,"confidence":0.90}]},{"dt_s":0.0166,"capture_to_input_latency_s":0.033,"truth_x":0.26,"truth_y":0.50,"detections":[{"class_id":1,"cx":0.24,"cy":0.50,"width":0.08,"height":0.08,"confidence":0.25}]}]"#,
            1,
        );
        assert!(trk_resp.contains("\"ok\":true") && trk_resp.contains("\"raw_drop_frames\":1"));

        let mpck_out = tmp.path().join("minecraft.mpck");
        let pack_resp = server.mpck_pack_workspace_sync(&MpckPackWorkspaceArgs {
            slug: "minecraft".into(),
            output_path: mpck_out.to_string_lossy().into_owned(),
            decision_records_jsonl_path: None,
            audit_log_path: None,
        });
        assert!(pack_resp.contains("\"ok\":true") && pack_resp.contains("minecraft-cartridge"));
        let ver_resp = server.mpck_verify_sync(&mpck_out.to_string_lossy());
        assert!(ver_resp.contains("\"ok\":true") && ver_resp.contains("CapabilityVerified"));

        let soak_resp = server.run_sandbox_soak_sync(200);
        assert!(soak_resp.contains("\"ok\":true") && soak_resp.contains("panic_release_verified"));

        let ev_resp = server.query_evidence_chains_sync("minecraft", None, None);
        assert!(ev_resp.contains("\"ok\":true") && ev_resp.contains("evidence_chains"));

        let plc_resp = server.plc_rung_dryrun_sync(&PlcRungDryRunArgs {
            rungs_json: r#"[{"rung_index":0,"comment":"Safety","contacts":[{"Xic":{"tag":"target.foreground"}}],"coils":[{"Ote":{"tag":"CMD.GO"}}]}]"#.into(),
            tags: Some(std::collections::HashMap::from([("target.foreground".into(), 0.0)])),
            delta_time_ms: Some(50.0),
        });
        assert!(plc_resp.contains("\"ok\":true") && plc_resp.contains("blocked_contacts"));

        let onboard_resp = server.onboard_attach_plan_sync(&OnboardAttachPlanArgs {
            slug: "minecraft".into(),
            hwnd: None,
            process_name: None,
            mode: Some("Observe".into()),
            profile: Some("dry_run".into()),
            record_path: None,
            demo_trace_json: None,
            knowledge_db_path: None,
        });
        assert!(onboard_resp.contains("\"ok\":true") && onboard_resp.contains("\"complete\""));

        let autofill_resp = server.autofill_skeleton_sync(
            r#"{"schemaVersion":1,"gameId":"minecraft","packRevision":"mc-0.2.0","samples":[{"tMs":10,"event":{"type":"keyDown","token":"SPACE","intent":"Jump"},"observation":{}}]}"#,
            None,
            None,
            2,
        );
        assert!(
            autofill_resp.contains("\"ok\":true") && autofill_resp.contains("patch_set_digest")
        );

        let dry_receipt = server.leaf_dry_run_sync("minecraft", "MoveForward");
        assert!(dry_receipt.contains("rejected"));

        #[cfg(feature = "w101-builtin")]
        {
            let combat_res = server.evaluate_combat_turn_sync(&EvaluateCombatTurnArgs {
                pips: 4,
                school: "fire".into(),
                player_hp: 2000,
                player_max_hp: 2500,
                enemy_hp: 500,
                card_name: "Meteor Strike".into(),
                card_pip_cost: 4,
                card_base_damage: 345,
            });
            assert!(combat_res.contains("\"ok\":true"));

            let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tools/fixtures/game_packs");
            let pack_dir = fixtures.join("pet-dance");
            let gates: serde_json::Value = serde_json::from_str(
                &server.check_offline_pack_gates_sync(&CheckOfflinePackGatesArgs {
                    pack_dir: pack_dir.to_string_lossy().into_owned(),
                    expected_path: None,
                }),
            )
            .unwrap();
            assert_eq!(gates["ok"], true, "{gates}");
            assert_eq!(gates["stages"].as_array().unwrap().len(), 4);
            let missing: serde_json::Value = serde_json::from_str(
                &server.check_offline_pack_gates_sync(&CheckOfflinePackGatesArgs {
                    pack_dir: fixtures.join("no-such-pack").to_string_lossy().into_owned(),
                    expected_path: None,
                }),
            )
            .unwrap();
            assert_eq!(missing["ok"], false);
            let replay: serde_json::Value = serde_json::from_str(
                &server.evaluate_offline_game_pack_sync(&EvaluateOfflineGamePackArgs {
                    pack_path: pack_dir.to_string_lossy().into_owned(),
                    session_path: fixtures.join("session.json").to_string_lossy().into_owned(),
                    expected_path: Some(
                        pack_dir
                            .join("expected.json")
                            .to_string_lossy()
                            .into_owned(),
                    ),
                }),
            )
            .unwrap();
            assert_eq!(replay["ok"], true, "{replay}");
            assert_eq!(replay["report"]["dispatches"], 0);

            let potion = |max_displacement: Option<usize>| -> serde_json::Value {
                let board = [
                    "red blue green red",
                    "purple red yellow blue",
                    "green blue yellow purple",
                    "yellow green purple blue",
                ]
                .map(|row| row.split(' ').map(String::from).collect::<Vec<_>>());
                serde_json::from_str(&server.solve_potion_motion_grid_sync(
                    &SolvePotionMotionGridArgs {
                        board: board.to_vec(),
                        allow_wrapping: Some(true),
                        limit: Some(5),
                        max_displacement,
                    },
                ))
                .unwrap()
            };
            let potion_res = potion(None);
            assert_eq!(potion_res["ok"], true, "{potion_res}");
            assert_eq!(potion_res["allow_wrapping"], true);
            assert!(potion_res["total_candidates"].as_u64().unwrap() > 0);
            assert!(potion_res["best_move"].is_object());
            assert!(potion_res["refill_move"].is_object());
            // No slide fits a limit of zero, the refill suggestion included.
            let held = potion(Some(0));
            assert_eq!(held["ok"], true, "{held}");
            assert!(
                held["best_move"].is_null() && held["refill_move"].is_null(),
                "{held}"
            );

            let ragged_potion: serde_json::Value = serde_json::from_str(
                &server.solve_potion_motion_grid_sync(&SolvePotionMotionGridArgs {
                    board: vec![vec!["red".into(), "blue".into()], vec!["green".into()]],
                    allow_wrapping: None,
                    limit: None,
                    max_displacement: None,
                }),
            )
            .unwrap();
            assert_eq!(ragged_potion["ok"], false);

            let obs = MaelstromMcpServer::with_privilege_ceiling(
                vec![],
                None,
                None,
                McpToolPrivilege::Observe,
            );
            let denied = obs.solve_potion_motion_grid_sync(&SolvePotionMotionGridArgs {
                board: vec![vec!["red".into()]],
                allow_wrapping: None,
                limit: None,
                max_displacement: None,
            });
            assert!(denied.contains("privilege_denied"));
            assert!(obs
                .evaluate_offline_game_pack_sync(&EvaluateOfflineGamePackArgs {
                    pack_path: String::new(),
                    session_path: String::new(),
                    expected_path: None,
                })
                .contains("privilege_denied"));

            let macro_res: serde_json::Value = serde_json::from_str(
                &server.compile_macro_demonstration_sync(&CompileMacroDemonstrationArgs {
                    inputs_json: r#"{"Events":[{"TimeMs":10,"Type":"key_down","Control":"W"},{"TimeMs":100,"Type":"key_down","Control":"W"},{"TimeMs":200,"Type":"key_down","Control":"X"}]}"#.into(),
                    telemetry_json: r#"{"snapshots":[{"TimeMs":10,"X":0,"Y":0,"Z":0,"Yaw":0},{"TimeMs":100,"X":50,"Y":0,"Z":0,"Yaw":0},{"TimeMs":200,"X":50,"Y":0,"Z":0,"Yaw":0,"DialogOpen":true}]}"#.into(),
                    title: Some("mcp-demo".into()),
                    epsilon: Some(15.0),
                }),
            )
            .unwrap();
            assert_eq!(macro_res["ok"], true, "{macro_res}");
            assert_eq!(macro_res["graph"]["node_count"], 2);
            let bad_macro: serde_json::Value = serde_json::from_str(
                &server.compile_macro_demonstration_sync(&CompileMacroDemonstrationArgs {
                    inputs_json: "[]".into(),
                    telemetry_json: "[]".into(),
                    title: None,
                    epsilon: Some(-5.0),
                }),
            )
            .unwrap();
            assert_eq!(bad_macro["ok"], false);
            assert!(obs
                .compile_macro_demonstration_sync(&CompileMacroDemonstrationArgs {
                    inputs_json: "[]".into(),
                    telemetry_json: "[]".into(),
                    title: None,
                    epsilon: None,
                })
                .contains("privilege_denied"));
        }
        assert_eq!(server.discover_workspaces(), vec!["minecraft"]);
        assert!(server
            .inspect_workspace_sync("minecraft")
            .contains("3d-action"));
        assert!(server
            .query_replay_index_sync("minecraft", Some("H1_snag"))
            .contains("ep_42"));

        #[cfg(feature = "w101-builtin")]
        {
            let mut normal = std::collections::HashMap::new();
            normal.insert("Meteor Strike".to_string(), 3);
            let enc_json = server.encode_deck_sync(DeckDefinition {
                normal,
                tc: Default::default(),
                item: Default::default(),
            });
            assert!(enc_json.contains("\"ok\":true"));
            let enc_val: serde_json::Value = serde_json::from_str(&enc_json).unwrap();
            let dec_json = server.decode_deck_sync(enc_val["encoded"].as_str().unwrap());
            assert!(dec_json.contains("Meteor Strike"));
        }

        let valid_wat = r#"(module (func (export "evaluate_tick") (param i32) (result i32) local.get 0 i32.const 7 i32.add))"#;
        let ok_res = server.probe_wasm_adapter_sync(valid_wat, 35, 10_000);
        assert!(ok_res.contains("\"ok\":true") && ok_res.contains("42"));

        let loop_wat = r#"(module (func (export "evaluate_tick") (param i32) (result i32) (loop $l br $l) i32.const 0))"#;
        let trap_res = server.probe_wasm_adapter_sync(loop_wat, 1, 1_000);
        assert!(trap_res.contains("\"ok\":false") && trap_res.contains("trap"));
    }

    #[test]
    fn mcp_least_privilege_ceiling_enforces_observe_propose_actuate() {
        // Default Propose ceiling allows read + dry-run tools, rejects Actuate pipe dispatch.
        let propose = MaelstromMcpServer::new(vec![]);
        assert_eq!(propose.privilege_ceiling(), McpToolPrivilege::Propose);
        let pipe_denied = propose.send_deck_pipe_command_sync(r"\\.\pipe\none", "{}");
        assert!(pipe_denied.contains("privilege_denied"));

        // Strict Observe ceiling rejects both Propose and Actuate tools while allowing Observe.
        let observe = MaelstromMcpServer::with_privilege_ceiling(
            vec!["w101".into()],
            None,
            None,
            McpToolPrivilege::Observe,
        );
        assert!(observe
            .leaf_dry_run_sync("w101", "MoveForward")
            .contains("privilege_denied"));
        assert!(observe
            .probe_wasm_adapter_sync("", 0, 10)
            .contains("privilege_denied"));
        // Observe ceiling permits `read_resident_data_snapshot` (fails closed on missing args, not privilege_denied).
        let data_err = observe.read_resident_data_snapshot_sync(None, None, None);
        assert!(!data_err.contains("privilege_denied"), "{data_err}");
        assert!(data_err.contains("missing pipe_name"), "{data_err}");
        assert_eq!(observe.discover_workspaces(), vec!["w101"]);

        let catalog = observe.tool_privilege_catalog();
        assert_eq!(catalog.len(), 92);
        assert_eq!(
            catalog
                .iter()
                .filter(|(_, p, allowed)| *p == McpToolPrivilege::Observe && *allowed)
                .count(),
            58
        );
        assert_eq!(
            catalog
                .iter()
                .filter(|(_, p, allowed)| *p == McpToolPrivilege::Propose && !*allowed)
                .count(),
            33
        );
        assert_eq!(
            catalog
                .iter()
                .filter(|(_, p, allowed)| *p == McpToolPrivilege::Actuate && !*allowed)
                .count(),
            1
        );

        let drift_json = observe.evaluate_conformal_drift_sync(
            &[0.01, 0.02, 0.015, 0.025, 0.018],
            &[0.25, 0.28, 0.30, 0.27, 0.29],
            0.05,
            0.01,
            0.3,
        );
        assert!(drift_json.contains("DowngradeToNeedsRecheck"));
        assert!(observe
            .run_dst_fault_simulation_sync(42, 100)
            .contains("privilege_denied"));

        let scrubbed = observe.repro_redact_text_sync("contact dev@example.com token=xyz123");
        assert!(scrubbed.contains("[REDACTED_EMAIL]"));
        assert!(scrubbed.contains("[REDACTED_SECRET]"));
        assert!(observe
            .replay_purge_expired_sync(10_000, 5_000)
            .contains("privilege_denied"));
    }

    #[test]
    fn mcp_recorded_encounter_inspect_index_query_and_fail_closed() {
        use maelstrom_core::recording_env::{
            ClockAlignment, NeutralRecordedObservation, ObservationBinding, RecordedAssetKind,
            RecordedAssetRef, RecordedFrameRecord, RecordingManifest, ReplayModalityMask,
            ReplayNamespace, ViewportMetadata,
        };
        use std::collections::BTreeMap;

        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("replay.sqlite");
        let asset_bytes = br#"{"duel":"night-orb","round":1}"#;
        std::fs::write(dir.path().join("frame0.json"), asset_bytes).expect("write asset");
        let digest = maelstrom_core::virtual_patch::sha256_hex(asset_bytes);

        let ns = ReplayNamespace::new("mcp-rec-01").expect("ns");
        let binding = ObservationBinding {
            target_session_id: "mcp-rec-01".to_string(),
            target_window_id: "hwnd-5".to_string(),
            encounter_id: "night-orb-mcp".to_string(),
            actor_id: "wiz-1".to_string(),
            round: Some(1),
            revision: 1,
            card_instance_id: None,
        };
        let clock = ClockAlignment {
            source_clock_ms: 1000,
            virtual_time_ms: 1000,
            uncertainty_ms: 1,
            gap_ms: 0,
        };
        let obs = NeutralRecordedObservation {
            replay_namespace: ns,
            binding: binding.clone(),
            clock,
            modalities: ReplayModalityMask {
                pixels: false,
                ui_tree: false,
                telemetry: true,
            },
            in_combat: Some(true),
            entities: Vec::new(),
            party_vitals: Vec::new(),
            ordered_interrupts: Vec::new(),
            mitigation_expiries: Vec::new(),
            legal_action_candidates: Vec::new(),
            ui_tree_nodes: Vec::new(),
            events: Vec::new(),
            field_provenance: BTreeMap::new(),
            raw_unknown_fields: BTreeMap::new(),
        };
        let manifest = RecordingManifest {
            schema_version: 1,
            session_id: "mcp-rec-01".to_string(),
            target_window_id: "hwnd-5".to_string(),
            game_id: "wizard101".to_string(),
            viewport: ViewportMetadata {
                width: 1280,
                height: 720,
                dpi: 96,
                build_id: "w101-mcp".to_string(),
                schema_version: 1,
            },
            assets: vec![RecordedAssetRef {
                asset_id: "a0".to_string(),
                relative_path: "frame0.json".to_string(),
                sha256: digest,
                kind: RecordedAssetKind::TelemetrySnapshot,
                byte_len: asset_bytes.len() as u64,
            }],
            frames: vec![RecordedFrameRecord {
                frame_id: "f0".to_string(),
                clock,
                binding,
                asset_ids: vec!["a0".to_string()],
                pixel_observation: None,
                ui_tree_observation: None,
                telemetry_observation: Some(obs),
                raw_unknown_fields: BTreeMap::new(),
                scorer_truth: None,
            }],
        };
        let manifest_path = dir.path().join("manifest.json");
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).expect("json"),
        )
        .expect("write manifest");

        let observe = MaelstromMcpServer::with_privilege_ceiling(
            vec!["w101".into()],
            None,
            Some(db_path.clone()),
            McpToolPrivilege::Observe,
        );
        // Observe allows read-only inspect, denies Propose index write.
        let insp: serde_json::Value =
            serde_json::from_str(&observe.inspect_recorded_encounter_sync(
                &manifest_path.to_string_lossy(),
                &dir.path().to_string_lossy(),
                Some(1000),
                "telemetry_only",
            ))
            .expect("inspect json");
        assert_eq!(insp["ok"], true, "{insp}");
        assert_eq!(insp["physical_dispatch_allowed"], false);
        assert!(observe
            .index_recorded_encounter_sync(
                &manifest_path.to_string_lossy(),
                &dir.path().to_string_lossy(),
                true,
            )
            .contains("privilege_denied"));

        // Propose indexes cleanly, and Observe queries it back.
        let propose = MaelstromMcpServer::with_paths(vec!["w101".into()], None, Some(db_path));
        let idx: serde_json::Value = serde_json::from_str(&propose.index_recorded_encounter_sync(
            &manifest_path.to_string_lossy(),
            &dir.path().to_string_lossy(),
            true,
        ))
        .expect("index json");
        assert_eq!(idx["ok"], true, "{idx}");

        let queried: serde_json::Value = serde_json::from_str(
            &observe.query_recorded_encounters_sync(Some("wizard101"), Some("w101-mcp"), 10),
        )
        .expect("query json");
        assert_eq!(queried["ok"], true, "{queried}");
        assert_eq!(queried["count"], 1);

        // Corrupt asset on disk -> inspect fails closed!
        std::fs::write(dir.path().join("frame0.json"), b"tampered").expect("tamper");
        let corrupt: serde_json::Value =
            serde_json::from_str(&observe.inspect_recorded_encounter_sync(
                &manifest_path.to_string_lossy(),
                &dir.path().to_string_lossy(),
                Some(1000),
                "telemetry_only",
            ))
            .expect("corrupt json");
        assert_eq!(corrupt["ok"], false, "{corrupt}");

        // A rooted asset path would escape recording_dir on join; it is refused before any read.
        let mut rooted = manifest.clone();
        rooted.assets[0].relative_path = String::from("/frame0.json");
        let rooted_path = dir.path().join("rooted.json");
        std::fs::write(&rooted_path, serde_json::to_string(&rooted).expect("json"))
            .expect("write rooted manifest");
        let escaped = observe.inspect_recorded_encounter_sync(
            &rooted_path.to_string_lossy(),
            &dir.path().to_string_lossy(),
            Some(1000),
            "telemetry_only",
        );
        assert!(escaped.contains("unsafe relative_path"), "{escaped}");
    }

    #[test]
    fn parse_serve_mcp_args_defaults_to_observe_and_enforces_strict_flags() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let default_args = parse_serve_mcp_args(&s(&["--serve-mcp"])).unwrap();
        assert_eq!(default_args.privilege, McpToolPrivilege::Observe);
        assert!(default_args.games_dir.is_none());
        assert!(default_args.replay_db.is_none());
        assert!(default_args.workspaces.is_empty());

        let full = parse_serve_mcp_args(&s(&[
            "--serve-mcp",
            "--privilege",
            "propose",
            "--games-dir",
            "games",
            "--replay-db",
            "replay.sqlite",
            "--workspace",
            "w101",
            "--workspace",
            "minecraft",
        ]))
        .unwrap();
        assert_eq!(full.privilege, McpToolPrivilege::Propose);
        assert_eq!(full.games_dir, Some(PathBuf::from("games")));
        assert_eq!(full.replay_db, Some(PathBuf::from("replay.sqlite")));
        assert_eq!(full.workspaces, vec!["w101", "minecraft"]);

        assert!(parse_serve_mcp_args(&s(&["lead", "--serve-mcp"])).is_err());
        assert!(parse_serve_mcp_args(&s(&["--serve-mcp", "--privilege", "admin"])).is_err());
        assert!(parse_serve_mcp_args(&s(&[
            "--serve-mcp",
            "--privilege",
            "observe",
            "--privilege",
            "actuate",
        ]))
        .is_err());
        assert!(parse_serve_mcp_args(&s(&["--serve-mcp", "--unknown"])).is_err());
        assert!(parse_serve_mcp_args(&s(&["--serve-mcp", "--games-dir"])).is_err());
    }

    #[test]
    fn stdio_jsonrpc_handles_lifecycle_list_call_and_enforces_privilege() {
        let server = MaelstromMcpServer::with_privilege_ceiling(
            vec!["w101".into(), "minecraft".into()],
            None,
            None,
            McpToolPrivilege::Observe,
        );
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"system_introspect\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{\"name\":\"probe_wasm_adapter\",\"arguments\":{\"wat_source\":\"(module)\",\"arg\":1}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"no_such_method\"}\n",
            "{not valid json\n"
        );
        let mut out = Vec::new();
        server
            .serve_stdio(std::io::Cursor::new(input.as_bytes()), &mut out)
            .unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        // 7 replies (notifications/initialized produces none).
        assert_eq!(lines.len(), 7, "got: {text}");
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[0]["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(lines[1]["id"], 2);
        assert_eq!(lines[2]["id"], 3);
        assert_eq!(lines[2]["result"]["tools"].as_array().unwrap().len(), 92);
        assert_eq!(lines[3]["id"], 4);
        assert_eq!(lines[3]["result"]["isError"], false);
        assert!(lines[3]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"tool_count\":92"));
        // Propose tool denied under Observe ceiling.
        assert_eq!(lines[4]["id"], 5);
        assert_eq!(lines[4]["result"]["isError"], true);
        assert!(lines[4]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("privilege_denied"));
        assert_eq!(lines[5]["error"]["code"], -32601);
        assert_eq!(lines[6]["error"]["code"], -32700);
    }

    #[test]
    fn dispatch_tool_json_covers_every_registered_tool_in_router() {
        let server = MaelstromMcpServer::with_privilege_ceiling(
            vec!["w101".into()],
            None,
            None,
            McpToolPrivilege::Observe,
        );
        let tools = server.tool_router.list_all();
        assert_eq!(tools.len(), 92);
        for tool in tools {
            let res = server.dispatch_tool_json(
                tool.name.as_ref(),
                serde_json::Value::Object(serde_json::Map::new()),
            );
            if let Err((_, msg)) = res {
                assert!(
                    !msg.starts_with("Unknown tool:"),
                    "registered tool '{}' missing from dispatch_tool_json",
                    tool.name
                );
            }
        }
        let err = server
            .dispatch_tool_json("nonexistent_tool", serde_json::json!({}))
            .unwrap_err();
        assert_eq!(err.0, -32602);
        assert!(err.1.starts_with("Unknown tool:"));
    }

    #[test]
    fn orphaned_core_reflex_and_w101_modules_execute_through_mcp_tools() {
        let server = MaelstromMcpServer::new(vec!["w101".into()]);

        // 1. `maelstrom_core::pack_store::RStarSpatialIndex`
        let corr: serde_json::Value = serde_json::from_str(&server.query_spatial_corridor_sync(
            &QuerySpatialCorridorArgs {
                entities_json: r#"[{"id":"mob-a","x":10.0,"y":5.0,"radius":2.0},{"id":"mob-b","x":95.0,"y":95.0,"radius":1.0}]"#.into(),
                min_x: 0.0,
                min_y: 0.0,
                max_x: 20.0,
                max_y: 20.0,
                redb_path: None,
                pack_key: None,
            },
        ))
        .expect("corridor json");
        assert_eq!(corr["ok"], true, "{corr}");
        assert_eq!(corr["hit_count"], 1, "{corr}");

        // 2. `maelstrom_reflex::inventory_lock_vision`
        let mut bgra = Vec::with_capacity(16 * 16 * 4);
        for _ in 0..(16 * 16) {
            bgra.extend_from_slice(&[20, 195, 245, 255]); // bright gold padlock pixel
        }
        let locks: serde_json::Value = serde_json::from_str(&server.inspect_inventory_locks_sync(
            &InspectInventoryLocksArgs {
                bgra_path: None,
                bgra_bytes: Some(bgra),
                width: 16,
                height: 16,
                badge_rects: vec![[0.0, 0.0, 1.0, 1.0]],
            },
        ))
        .expect("locks json");
        assert_eq!(locks["ok"], true, "{locks}");
        assert_eq!(locks["observations"][0]["is_locked"], true, "{locks}");

        // 3. `maelstrom_reflex::reflex_coordinator`
        let cyc: serde_json::Value = serde_json::from_str(&server.evaluate_reflex_cycle_sync(
            &EvaluateReflexCycleArgs {
                width: Some(320),
                height: Some(180),
                fill_bgra: Some([40, 50, 60, 255]),
                now_ms: Some(120.0),
                is_focused: Some(true),
                click_norm: None,
            },
        ))
        .expect("reflex cycle json");
        assert_eq!(cyc["ok"], true, "{cyc}");

        // 4–8. `maelstrom_w101` specialist bridges (`w101-builtin` enabled vs disabled fail-closed).
        let distill: serde_json::Value = serde_json::from_str(
            &server.w101_distill_demonstration_sync(
                r#"{"session_name":"CommonsWalk","samples":[{"timestamp_ms":0.0,"zone":"COMMONS","x":0.0,"y":0.0,"z":0.0},{"timestamp_ms":500.0,"zone":"UNICORN_WAY","x":10.0,"y":5.0,"z":0.0}]}"#,
            ),
        )
        .expect("distill json");
        let inv: serde_json::Value =
            serde_json::from_str(&server.w101_plan_inventory_cleanup_sync("{}")).expect("inv json");
        let fish: serde_json::Value =
            serde_json::from_str(&server.w101_minigame_fishing_bridge_sync(
                r#"{"now_ms":1050.0,"waiting_for_bite":true,"splash_cue_timestamp_ms":1000.0}"#,
            ))
            .expect("fish json");
        let nav: serde_json::Value = serde_json::from_str(&server.w101_plan_navigation_leg_sync(
            r#"{"current_zone":"COMMONS","goal_zone":"UNICORN_WAY"}"#,
        ))
        .expect("nav json");
        let auto: serde_json::Value = serde_json::from_str(
            &server.w101_evaluate_autopilot_tick_sync(
                r#"{"snapshot":{"active_ui_prompt_text":"Buy with Crowns?","is_safe_from_mobs":true}}"#,
            ),
        )
        .expect("auto json");

        #[cfg(feature = "w101-builtin")]
        {
            assert_eq!(distill["ok"], true, "{distill}");
            assert_eq!(distill["portal_links_distilled"], 1, "{distill}");
            assert_eq!(inv["ok"], true, "{inv}");
            assert_eq!(fish["ok"], true, "{fish}");
            assert_eq!(fish["decision"]["StrikeBobber"]["key"], "SPACE", "{fish}");
            assert_eq!(nav["ok"], true, "{nav}");
            assert_eq!(auto["ok"], true, "{auto}");
            assert_eq!(auto["decision"]["crown_blocked"], true, "{auto}");
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            assert_eq!(distill["ok"], false);
            assert_eq!(inv["ok"], false);
            assert_eq!(fish["ok"], false);
            assert_eq!(nav["ok"], false);
            assert_eq!(auto["ok"], false);
        }
    }

    #[test]
    fn test_mcp_server_integration() {
        let server = MaelstromMcpServer::new(vec!["w101".into()]);
        let reply = server
            .dispatch_tool_json(
                "evaluate_combat_turn",
                serde_json::json!({
                    "school": "Fire",
                    "pips": 3,
                    "card_name": "Fire Cat",
                    "card_pip_cost": 1,
                    "card_base_damage": 120,
                    "player_hp": 850,
                    "player_max_hp": 1000,
                    "enemy_hp": 100
                }),
            )
            .expect("dispatch evaluate_combat_turn");
        let parsed: serde_json::Value = serde_json::from_str(&reply).expect("json");
        #[cfg(feature = "w101-builtin")]
        {
            assert_eq!(parsed["ok"], true, "{parsed}");
            assert!(
                parsed["decision"]
                    .as_str()
                    .unwrap_or("")
                    .contains("Fire Cat"),
                "{parsed}"
            );
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            assert_eq!(parsed["ok"], false, "{parsed}");
        }
    }

    #[test]
    fn scan_skeleton_ladder_decides_over_a_pack_skeleton_under_observe() {
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root");
        let observe = MaelstromMcpServer::with_privilege_ceiling(
            vec![],
            Some(repo_root.join("games")),
            None,
            McpToolPrivilege::Observe,
        );
        let program = r#"{"program_id": "p", "rungs": [{"rung_index": 0, "comment": "",
            "contacts": [{"Compare": {"tag": "/ui/hud/health#obs.vital.health_ratio", "op": "Less", "threshold": 0.3}}],
            "coils": [{"Ote": {"tag": "card.recover"}}]}],
            "card_coils": [{"coil_tag": "card.recover", "card_id": "use_recovery",
            "fill_ins": {"health": {"kind": "tag", "tag": "/ui/hud/health#obs.vital.health_ratio"}}}]}"#;
        let run = |slug: &str, health: f64| -> serde_json::Value {
            serde_json::from_str(&observe.scan_skeleton_ladder_sync(&ScanSkeletonLadderArgs {
                slug: slug.into(),
                program_json: program.into(),
                readings: vec![
                    SkeletonReadingArg {
                        key: "vital.health_ratio".into(),
                        value: serde_json::json!(health),
                        plane: None,
                    },
                    SkeletonReadingArg {
                        key: "world.player.pose_xyz".into(),
                        value: serde_json::json!([1.0, 2.0, 3.0]),
                        plane: Some("process".into()),
                    },
                ],
            }))
            .unwrap()
        };
        for slug in ["minecraft", "w101"] {
            let low = run(slug, 0.2);
            assert_eq!(low["ok"], true, "{low}");
            assert_eq!(
                low["report"]["requests"][0]["card_id"], "use_recovery",
                "{low}"
            );
            assert_eq!(
                low["report"]["requests"][0]["params"]["health"], 0.2,
                "{low}"
            );
            assert_eq!(
                low["mounted"][1]["nodes"], 1,
                "{slug}: pose on the player: {low}"
            );
            let fine = run(slug, 0.9);
            assert_eq!(fine["report"]["requests"], serde_json::json!([]), "{fine}");
        }
        let bad: serde_json::Value =
            serde_json::from_str(&observe.scan_skeleton_ladder_sync(&ScanSkeletonLadderArgs {
                slug: "minecraft".into(),
                program_json: program.replace(
                    r#"{"Ote": {"tag": "card.recover"}}"#,
                    r#"{"Ote": {"tag": "sys.health_pct"}}"#,
                ),
                readings: vec![],
            }))
            .unwrap();
        assert_eq!(
            bad["ok"], false,
            "a program that writes an input is refused: {bad}"
        );
    }

    #[test]
    fn marionette_matrix_save_facts_and_w101_memory_profile_work_under_observe_ceiling() {
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root");
        let observe = MaelstromMcpServer::with_privilege_ceiling(
            vec![],
            Some(repo_root.join("games")),
            None,
            McpToolPrivilege::Observe,
        );

        let mat: serde_json::Value =
            serde_json::from_str(&observe.inspect_marionette_matrix_sync()).unwrap();
        assert_eq!(mat["ok"], true, "{mat}");
        assert_eq!(mat["matrix"]["gaps"]["w101"], 0, "{mat}");
        assert_eq!(mat["matrix"]["gaps"]["minecraft"], 0, "{mat}");

        let save: serde_json::Value =
            serde_json::from_str(&observe.decode_minecraft_save_facts_sync(
                Some("key_key.jump:key.keyboard.space\n"),
                Some(r#"{"DataVersion":1,"stats":{"minecraft:custom":{"minecraft:jump":7}}}"#),
                None,
            ))
            .unwrap();
        assert_eq!(save["ok"], true, "{save}");
        assert_eq!(save["report"]["key_bindings"]["Jump"], 0x20, "{save}");

        let mem_prof: serde_json::Value =
            serde_json::from_str(&observe.validate_memory_plane_profile_sync(Some("w101"), None))
                .unwrap();
        assert_eq!(mem_prof["ok"], true, "{mem_prof}");
        assert_eq!(mem_prof["binding_count"], 3, "{mem_prof}");
        // Minecraft carries the player pose chain found live (owner grant 2026-12-09).
        let mc_prof: serde_json::Value = serde_json::from_str(
            &observe.validate_memory_plane_profile_sync(Some("minecraft"), None),
        )
        .unwrap();
        assert_eq!(mc_prof["ok"], true, "{mc_prof}");
        assert_eq!(mc_prof["binding_count"], 1, "{mc_prof}");

        // Shadow-ECS & dual-plane lexicon inspection across all 3 shipped workspaces under Observe ceiling.
        for (slug, expected_mode) in [
            ("w101", "memory_and_ui_tree"),
            ("minecraft", "memory_and_ui_tree"),
            ("dodge", "unsupported"),
        ] {
            let res: serde_json::Value = serde_json::from_str(
                &observe.inspect_shadow_ecs_skeleton_sync(&InspectShadowEcsSkeletonArgs {
                    slug: Some(slug.into()),
                    lexicon_json: None,
                    spawn_archetype: (slug == "w101").then(|| "w101:enemy-variant-924".to_string()),
                    query_component: (slug == "w101").then(|| "reality.entity.hostile".to_string()),
                }),
            )
            .unwrap();
            assert_eq!(res["ok"], true, "{slug}: {res}");
            assert_eq!(res["summary"]["process_mode"], expected_mode, "{res}");
            if slug == "w101" {
                assert!(
                    res["summary"]["dual_plane_node_count"]
                        .as_u64()
                        .unwrap_or(0)
                        >= 2,
                    "{res}"
                );
                let paths = res["matched_paths"].as_array().unwrap();
                assert!(
                    paths
                        .iter()
                        .any(|p| p.as_str().unwrap_or("").contains("enemy-variant-924")),
                    "{res}"
                );
            }
        }

        let som: serde_json::Value = serde_json::from_str(&observe.compose_vlm_som_preview_sync(
            &ComposeVlmSomPreviewArgs {
                slug: "w101".into(),
                width: Some(320),
                height: Some(120),
            },
        ))
        .unwrap();
        assert_eq!(som["ok"], true, "{som}");
        assert!(som["summary"]["som_mark_count"].as_u64().unwrap_or(0) >= 1);

        let prof: serde_json::Value = serde_json::from_str(&observe.profile_engine_workspace_sync(
            &ProfileEngineWorkspaceArgs {
                workspace_id: "unity_demo".into(),
                entries: vec!["UnityPlayer.dll".into(), "GameAssembly.dll".into()],
                config_text: Some("MoveForward=W\n".into()),
                has_memory_bindings: Some(false),
            },
        ))
        .unwrap();
        assert_eq!(prof["ok"], true, "{prof}");
        assert_eq!(prof["report"]["engine_family"], "unity_il2_cpp");
        assert_eq!(prof["report"]["priming_tier"], "tier2_surface_primed");
        assert_eq!(prof["prior_audit"]["total_priors"], 1);

        let mc_ach: serde_json::Value = serde_json::from_str(
            &observe.evaluate_mc_achievement_corpus_sync(&EvaluateMcAchievementCorpusArgs {
                corpus_path: Some(
                    repo_root
                        .join("workspaces/minecraft-achievements/corpus_manifest.json")
                        .to_string_lossy()
                        .to_string(),
                ),
            }),
        )
        .unwrap();
        assert_eq!(mc_ach["ok"], true, "{mc_ach}");
        assert_eq!(mc_ach["scorecard_status"], "Pass");

        let cat_res: serde_json::Value = serde_json::from_str(
            &observe.query_resident_data_plane_sync(&QueryResidentDataPlaneArgs {
                verb: "catalog".into(),
                slug: Some("minecraft".into()),
                data_root: None,
                topic: None,
                after_seq: None,
                window_attached: Some(false),
            }),
        )
        .unwrap();
        assert_eq!(cat_res["ok"], true, "{cat_res}");
        assert!(cat_res["fact_count"].as_u64().unwrap_or(0) >= 1);

        let const_res: serde_json::Value = serde_json::from_str(
            &observe.inspect_achievement_constellation_sync(&InspectAchievementConstellationArgs {
                workspace_id: Some("minecraft".into()),
                limit: Some(5),
                qualification_receipt_paths: Vec::new(),
                in_world_hud_confirmed: None,
            }),
        )
        .unwrap();
        assert_eq!(const_res["ok"], true, "{const_res}");
        assert_eq!(const_res["summary"]["total_nodes"], 212);
    }
}
