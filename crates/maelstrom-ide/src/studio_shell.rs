//! `studio_shell`: Game-neutral 4-zone Maelstrom Studio IDE model (`PROP-RUST-UI-01`)
//! with Obsidian/Cyan telemetry palette, VS Code-style Command Palette (`Ctrl+Shift+P`),
//! `BizHawk TAStudio`-style `InputRoll` frame scrubber, and Workload Presets.

use egui::Color32;
use serde::{Deserialize, Serialize};

/// Obsidian + Cyan telemetry palette (`PROP-RUST-UI-01`).
pub struct StudioTheme;

impl StudioTheme {
    pub const OBSIDIAN_BG: Color32 = Color32::from_rgb(0x0B, 0x0E, 0x14);
    pub const PANEL_BG: Color32 = Color32::from_rgb(0x12, 0x17, 0x21);
    pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x00, 0xE5, 0xFF);
    pub const STATUS_OK: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);
    pub const STATUS_WARN: Color32 = Color32::from_rgb(0xF3, 0x9C, 0x12);
    pub const STATUS_FAULT: Color32 = Color32::from_rgb(0xE7, 0x4C, 0x3C);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StudioZone {
    LeftWorkspaceTree,
    CenterCaptureViewport,
    RightTelemetryInspector,
    BottomInputRollAndLogs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkloadPreset {
    KineticLoop60Hz,
    Wizard101Combat,
    UnseenGameOnboarding,
}

impl WorkloadPreset {
    pub fn defaults(self) -> (u8, u8, u8) {
        // (latency_strictness, determinism_priority, environment_novelty)
        match self {
            Self::KineticLoop60Hz => (95, 90, 15),
            Self::Wizard101Combat => (80, 85, 35),
            Self::UnseenGameOnboarding => (55, 65, 90),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputRollEntry {
    pub frame_index: u64,
    pub timestamp_ms: u64,
    pub input_summary: String,
    pub drive_mode: String,
    pub active_card_id: String,
    pub shadow_disagreement: bool,
}

/// Side-by-side frame diff for Differential "Ghost Racing" A/B replay (`PROP-SCORE-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhostAbFrameDiff {
    pub frame_index: u64,
    pub baseline_input: String,
    pub candidate_input: String,
    pub baseline_card_id: String,
    pub candidate_card_id: String,
    pub diverged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioCommand {
    pub id: String,
    pub label: String,
    pub shortcut: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnboardingStage {
    AttachWindow,
    PickArchetypePreset,
    ShadowModeGrounding,
    DryRunVerify,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnboardingWizardState {
    pub stage: OnboardingStage,
    pub attached_exe: Option<String>,
    /// Selected or host-resolved target HWND carried into `AttachPacket` (`Observe`-only).
    #[serde(default)]
    pub attached_hwnd: Option<u64>,
    pub archetype: String,
    pub shadow_samples_collected: u32,
    pub dry_run_passed: bool,
}

impl Default for OnboardingWizardState {
    fn default() -> Self {
        Self {
            stage: OnboardingStage::AttachWindow,
            attached_exe: None,
            attached_hwnd: None,
            archetype: "3d-action".into(),
            shadow_samples_collected: 0,
            dry_run_passed: false,
        }
    }
}

impl OnboardingWizardState {
    pub fn advance(&mut self) {
        self.stage = match self.stage {
            OnboardingStage::AttachWindow if self.attached_exe.is_some() => {
                OnboardingStage::PickArchetypePreset
            }
            OnboardingStage::PickArchetypePreset => OnboardingStage::ShadowModeGrounding,
            OnboardingStage::ShadowModeGrounding if self.shadow_samples_collected >= 10 => {
                OnboardingStage::DryRunVerify
            }
            OnboardingStage::DryRunVerify if self.dry_run_passed => OnboardingStage::Completed,
            other => other,
        };
    }

    /// Builds a safe `Observe`-by-default [`maelstrom_core::onboard_packet::AttachPacket`]
    /// from the current Studio wizard state (`PROP-ONBOARD-ATTACH-01`).
    pub fn build_attach_packet(&self, slug: &str) -> maelstrom_core::onboard_packet::AttachPacket {
        maelstrom_core::onboard_packet::AttachPacket {
            slug: slug.to_string(),
            hwnd: self.attached_hwnd,
            process_name: self.attached_exe.clone(),
            mode: maelstrom_core::onboard_packet::OnboardPermissionMode::Observe,
            profile: maelstrom_core::onboard_packet::OnboardRunProfile::DryRun,
            record_path: None,
            expected_build_fingerprint: None,
            expected_image_sha256: None,
        }
    }

    /// Synchronizes wizard state directly from a host [`maelstrom_core::onboard_packet::OnboardSessionReport`].
    pub fn sync_from_report(
        &mut self,
        report: &maelstrom_core::onboard_packet::OnboardSessionReport,
    ) {
        use maelstrom_core::onboard_packet::OnboardTerminalDisposition;
        if report.resolved_hwnd.is_some() {
            self.attached_hwnd = report.resolved_hwnd;
        }
        match report.disposition {
            OnboardTerminalDisposition::HardBlock | OnboardTerminalDisposition::Cancelled => {
                self.dry_run_passed = false;
            }
            OnboardTerminalDisposition::InProgress => {
                if self.attached_exe.is_none() && report.resolved_hwnd.is_some() {
                    self.attached_exe =
                        Some(format!("hwnd:0x{:X}", report.resolved_hwnd.unwrap_or(0)));
                }
                if report.candidate_bindings > 0 {
                    self.shadow_samples_collected = self
                        .shadow_samples_collected
                        .max((report.candidate_bindings as u32).saturating_mul(10));
                }
                self.stage = OnboardingStage::ShadowModeGrounding;
            }
            OnboardTerminalDisposition::Complete => {
                if report.cleanup_verified {
                    self.dry_run_passed = true;
                    self.stage = OnboardingStage::Completed;
                }
            }
        }
    }
}

/// Pure-state model for the 4-zone Maelstrom Studio shell.
/// Live back-end health & self-scaling telemetry surfaced in Studio `ArbiterTelemetry`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeHealthTelemetry {
    pub resource_tier: String,
    pub gpu_name: String,
    pub target_capture_hz: u32,
    pub vram_budget_mib: u64,
    pub tick_slack_us: u32,
    pub late_discards: usize,
    pub multiview_status: String,
    pub drift_verdict: String,
    pub pool_reuses: u64,
    pub pool_dropped_frames: u64,
    pub pool_high_water_bytes: usize,
}

impl Default for RuntimeHealthTelemetry {
    fn default() -> Self {
        Self {
            resource_tier: "Unprobed".into(),
            gpu_name: "Unknown".into(),
            target_capture_hz: 0,
            vram_budget_mib: 0,
            tick_slack_us: 0,
            late_discards: 0,
            multiview_status: "Unknown".into(),
            drift_verdict: "Unknown".into(),
            pool_reuses: 0,
            pool_dropped_frames: 0,
            pool_high_water_bytes: 0,
        }
    }
}

/// Durable on-disk record of an in-flight or reconciliation-held Studio `"step"` caller key
/// (`P-21`, `STUDIO-KEYED-PIPE`). Persisted before the pipe send so a Studio crash or exit
/// recovers the exact same `request_id` on restart instead of minting a fresh key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedPendingStepKey {
    pub schema_version: u32,
    pub pipe_name: String,
    pub request_id: String,
    #[serde(default)]
    pub reconciliation_hold: Option<String>,
}

/// Companion temporary path used for crash-safe durable writes of [`PersistedPendingStepKey`].
fn pending_step_tmp_path(path: &std::path::Path) -> std::path::PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    std::path::PathBuf::from(os)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudioShellState {
    pub active_workspace: Option<String>,
    pub preset: WorkloadPreset,
    pub latency_strictness: u8,
    pub determinism_priority: u8,
    pub environment_novelty: u8,
    pub command_palette_open: bool,
    pub command_query: String,
    pub commands: Vec<StudioCommand>,
    pub input_roll: Vec<InputRollEntry>,
    pub selected_frame: usize,
    pub onboarding: OnboardingWizardState,
    pub draft_manifest_json: String,
    pub draft_manifest_status: Option<String>,
    pub os_capabilities_line: String,
    /// Optional host data-root folder mirrored from `IdeState.native_data_root` or edited in the
    /// Studio shell pane so the shell pane's step button binds `<data_root>/studio-pending-step.toml`
    /// before sending keyed steps (`P-25`).
    #[serde(default)]
    pub host_data_root_input: String,
    pub pipe_name: String,
    pub last_pipe_response: Option<String>,
    /// Stable caller `request_id` retained across transport failures or reconciliation-required
    /// holds so Studio retries never allocate a fresh key for an unconfirmed step (`P-21`).
    #[serde(default)]
    pub pending_step_request_id: Option<String>,
    /// Host pipe name bound to `pending_step_request_id` when it was allocated or reloaded,
    /// preventing a mid-flight pipe edit from sending host A's pending key to host B.
    #[serde(default)]
    pub pending_step_pipe_name: Option<String>,
    /// Explicit reconciliation-hold message set when the host reports `ReconciliationRequired`
    /// or when a persisted pending-step journal is corrupt. Blocks minting a fresh step key
    /// until the operator explicitly acknowledges reconciliation (`P-23`).
    #[serde(default)]
    pub pending_step_reconciliation_hold: Option<String>,
    /// Optional caller-injected path (e.g. `<data_root>/studio-pending-step.toml`) used to
    /// persist `pending_step_request_id` durably across Studio exits (`STUDIO-KEYED-PIPE`).
    #[serde(default)]
    pub pending_step_journal_path: Option<std::path::PathBuf>,
    #[serde(default)]
    pub step_request_seq: u64,
    pub install_dir_input: String,
    pub mpck_path_input: String,
    pub mpck_status_line: Option<String>,
    pub health_telemetry: RuntimeHealthTelemetry,
    pub workshop: PackWorkshopState,
    pub build_spec_view: BuildSpecVisualizerState,
    pub episode_timeline: EpisodeTimelineState,
    #[serde(default)]
    pub recording_workbench: RecordedEncounterWorkbenchState,
    /// Offline Dueling Diego observer & validated report store state (`Launch Diego Observer.cmd`).
    #[serde(default)]
    pub diego_observer: DiegoObserverPaneState,
    /// Read-only Shadow-ECS, `[A#]` affordance, `TrustLevel` prior, and Action-Span Scrubber inspector (`PROP-STUDIO-ECS-INSPECTOR-01`).
    #[serde(default)]
    pub shadow_ecs_inspector: ShadowEcsInspectorState,
    /// Interactive `BuildSpec` phase DAG & fail-closed `DeckCard` (`decks.json`) authoring workbench (`ROADMAP` O3.2).
    #[serde(default)]
    pub deck_authoring: DeckAuthoringWorkbenchState,
    /// Active 4-Ring progressive-disclosure viewport tier (`PROP-STUDIO-PROGRESSIVE-UI-01`).
    #[serde(default)]
    pub ux_ring: UserExperienceRing,
    /// Optional `Ctrl+K` AI Steward proposal drawer state (`PROP-STUDIO-STEWARD-01`).
    #[serde(default)]
    pub steward_drawer: StewardDrawerState,
}

/// Four-ring progressive-disclosure UX complexity ladder (`PROP-STUDIO-PROGRESSIVE-UI-01`).
///
/// Defaults to [`UserExperienceRing::Player`] (`Ring 0`) so casual players see a clean 2-pane
/// tactical dashboard without memory offsets, PLC ladder rungs, or MCP telemetry clutter.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UserExperienceRing {
    /// Ring 0 (Default): Clean game viewport + plain-English status pill & Stop/Play button.
    #[default]
    Player,
    /// Ring 1: Unlocks visual card Deck Builder and recorded replay timeline scrubber.
    Tinkerer,
    /// Ring 2: Unlocks numeric threshold sliders, governor dials, and `Calibrate` trial workbench.
    Tuner,
    /// Ring 3: Full industrial workbench (Shadow-ECS, PLC ladder rungs, memory drift, MCP vault).
    Architect,
}

/// Studio panes gated by [`UserExperienceRing`] (`PROP-STUDIO-PROGRESSIVE-UI-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StudioProgressivePane {
    /// Core live/replay game viewport + ghost reticle.
    QuickPlayViewport,
    /// Plain-English status banner + 1-click Stop/Observe/Play mode selector.
    PlainEnglishStatus,
    /// Visual card & routine Deck Builder (`decks.json` / `BuildSpec` DAG).
    CardDeckBuilder,
    /// TAStudio-style replay scrubber & pinned Socratic spans.
    ReplayTimeline,
    /// Valence/CVT threshold dials & ROI sensitivity sliders.
    ThresholdSliders,
    /// `Calibrate`-mode somatic & visual trial runner (`P-48`).
    CalibrationTrials,
    /// Shadow-ECS `[A#]` affordances & dual-plane entity inspector.
    ShadowEcsInspector,
    /// Synthesized PLC ladder-logic rungs & crystallized Markov fault rules.
    PlcLadderRungs,
    /// Marionette pointer-chain drift & conformal calibration monitors.
    MemoryDriftPointers,
    /// Raw `.mpck` audit chain, WASM sidecars, and 91-tool MCP vault.
    McpVaultAudit,
}

/// Returns the ordered subset of Studio panes visible at `ring` (`PROP-STUDIO-PROGRESSIVE-UI-01`).
#[must_use]
pub fn visible_panes_for_ux_ring(ring: UserExperienceRing) -> Vec<StudioProgressivePane> {
    let mut panes = vec![
        StudioProgressivePane::QuickPlayViewport,
        StudioProgressivePane::PlainEnglishStatus,
    ];
    if ring >= UserExperienceRing::Tinkerer {
        panes.push(StudioProgressivePane::CardDeckBuilder);
        panes.push(StudioProgressivePane::ReplayTimeline);
    }
    if ring >= UserExperienceRing::Tuner {
        panes.push(StudioProgressivePane::ThresholdSliders);
        panes.push(StudioProgressivePane::CalibrationTrials);
    }
    if ring >= UserExperienceRing::Architect {
        panes.push(StudioProgressivePane::ShadowEcsInspector);
        panes.push(StudioProgressivePane::PlcLadderRungs);
        panes.push(StudioProgressivePane::MemoryDriftPointers);
        panes.push(StudioProgressivePane::McpVaultAudit);
    }
    panes
}

/// Translates internal diagnostic/fault codes into calm, actionable plain English for Ring 0/1
/// operators (`PROP-STUDIO-PROGRESSIVE-UI-01`).
#[must_use]
pub fn translate_fault_plain_english(fault_code: &str) -> String {
    match fault_code.trim() {
        "ANCHOR_DRIFT" => String::from(
            "HUD layout shifted (possible resolution or UI scale change). Run Quick Calibrate to re-align.",
        ),
        "KEEP_OUT_VETO" => String::from(
            "Paused before clicking a protected menu (Store, Delete, or Settings safety boundary).",
        ),
        "TTF_CRITICAL" => String::from(
            "Health or resource reserve is running low — shifting to defensive recovery.",
        ),
        "FOCUS_LOST" => String::from(
            "Game window is in the background — waiting quietly until you return.",
        ),
        "BIMODAL_STALL" => String::from(
            "Action had mixed results (possible animation cooldown or lag) — pausing for verification.",
        ),
        other => format!("Paused safely for check ({other})."),
    }
}

/// Non-blocking `Ctrl+K` / `Ctrl+Space` AI Steward & Clip-and-Talk Vibe-Compiler drawer state
/// (`PROP-STUDIO-STEWARD-01`, `PROP-VIBE-COMPILER-DIALOGUE-01`).
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct StewardDrawerState {
    /// Whether the `Ctrl+K` / `Ctrl+Space` Steward drawer is currently expanded.
    pub is_open: bool,
    /// Monotonic attempt counter; replies with `< active_attempt_seq` are dropped as stale.
    pub active_attempt_seq: u64,
    /// Operator question, plain-English vibe directive, or fault-explanation prompt.
    pub prompt_input: String,
    /// Currently pending `Candidate`-only Steward proposal awaiting operator Preview or Discard.
    pub pending_proposal: Option<maelstrom_platform::steward_provider::StewardProposal>,
    /// Last routing or refusal-fallback status message.
    pub status_banner: Option<String>,
    /// Auto-attached `.mpck` Dashcam or Co-Pilot recording tick span (`[ 📼 Last 15s Clip ]`).
    pub attached_recording_span: Option<(u64, u64)>,
    /// Auto-attached replay playhead / `Alt`-lasso region chip (`[ 📍 Frame #... · 🎯 Region ]`).
    pub pinned_observation: Option<maelstrom_core::executive_state::ObservationPin>,
    /// Compiled `Candidate` Job Card currently staged or active in the composer.
    pub active_job_card: Option<maelstrom_core::executive_state::JobCardSpec>,
    /// Live bidirectional 4-line Plain-English readback (`GambitReceipt`).
    pub latest_gambit_receipt: Option<maelstrom_core::executive_state::GambitReceipt>,
    /// Pending `"Show-Me"` grounding micro-prompts requiring 1-click operator binding.
    pub pending_ambiguity_pins: Vec<maelstrom_core::executive_state::AmbiguityPin>,
    /// Fourth-wall conversational turns (intent clarifications, costly NPC branches, player whispers).
    pub fourth_wall_feed: Vec<maelstrom_core::executive_state::FourthWallTurn>,
    /// Active Guided-NPC / Main-Character autonomy leash (`PROP-PROTAGONIST-MCE-01`).
    pub autonomy_leash: maelstrom_core::gamer_cognition::AutonomyTier,
    /// Non-blocking GameMaster epistemic side-quest toast cards (`[Accept Detour]` / `[Stay on Track]`).
    pub pitched_side_quests: Vec<maelstrom_core::executive_state::EpistemicSideQuest>,
    /// Sub-vocal protagonist inner-monologue feed (`/umwelt/monologue/stream`).
    pub monologue_stream: Vec<String>,
}

/// Summary row for one registered window inside Studio's multi-window recorded encounter workbench.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiWindowPreviewRow {
    pub window_id: String,
    pub encounter_id: String,
    pub revision: u64,
    pub interrupt_count: usize,
    pub legal_candidate_count: usize,
    pub dispatches: usize,
    pub is_active: bool,
}

/// Read-only snapshot produced by [`StudioShellState::preview_multi_window_arbiter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiWindowArbiterPreview {
    pub observed_time_ms: u64,
    pub active_window_id: Option<String>,
    pub next_urgent_window_id: Option<String>,
    pub next_urgent_slack_ms: Option<u64>,
    pub total_dispatches: usize,
    pub windows: Vec<MultiWindowPreviewRow>,
}

/// Studio state for `PROP-RECORDING-ENV-01` replay scrubbing and multi-window arbiter inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedEncounterWorkbenchState {
    pub manifest_path_input: String,
    pub virtual_time_ms: u64,
    pub mode_label: String,
    pub last_replay_status: Option<String>,
    pub last_preview: Option<MultiWindowArbiterPreview>,
}

impl Default for RecordedEncounterWorkbenchState {
    fn default() -> Self {
        Self {
            manifest_path_input: "recordings/sample/manifest.json".to_string(),
            virtual_time_ms: 1000,
            mode_label: "FusedAll".to_string(),
            last_replay_status: None,
            last_preview: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackWorkshopState {
    pub diff_target_path_input: String,
    pub wasm_blob_id_input: String,
    pub wasm_payload_input: String,
    pub last_diff_summary: Option<String>,
    /// Path to a draft `pack.json` evaluated in the offline Workshop (`Launch Game Pack Workshop.cmd`).
    #[serde(default)]
    pub draft_pack_path_input: String,
    /// Path to a recorded `session.json` evaluated against `draft_pack_path_input`.
    #[serde(default)]
    pub draft_session_path_input: String,
    /// Optional second `pack.json` path compared head-to-head on `draft_session_path_input`.
    #[serde(default)]
    pub compare_pack_path_input: String,
    /// Last offline draft evaluation or comparison summary rendered in Studio.
    #[serde(default)]
    pub last_eval_summary: Option<String>,
}

impl Default for PackWorkshopState {
    fn default() -> Self {
        Self {
            diff_target_path_input: "dist/w101.mpck".to_string(),
            wasm_blob_id_input: "w101_fetch_quest_planner".to_string(),
            wasm_payload_input: r#"{"window_focused":false}"#.to_string(),
            last_diff_summary: None,
            draft_pack_path_input: "tools/fixtures/game_packs/pet-dance/pack.json".to_string(),
            draft_session_path_input: "tools/fixtures/game_packs/session.json".to_string(),
            compare_pack_path_input: String::new(),
            last_eval_summary: None,
        }
    }
}

/// Studio state for offline Dueling Diego frame observation and validated report publishing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiegoObserverPaneState {
    /// Example pack folder containing `examples.json` and PNG crops.
    pub pack_dir_input: String,
    /// Saved PNG frame path for single-frame observation.
    pub frame_path_input: String,
    /// Report JSON path for atomic report generation or schema checking.
    pub report_path_input: String,
    /// Last observer or validator status line.
    pub last_status: Option<String>,
}

impl Default for DiegoObserverPaneState {
    fn default() -> Self {
        Self {
            pack_dir_input: ".local/diego-observer/examples".to_string(),
            frame_path_input: String::new(),
            report_path_input: ".local/diego-observer/report.json".to_string(),
            last_status: None,
        }
    }
}

/// Single recorded action span (`Frame_Before -> Affordance -> Causal Delta`) for time-travel scrubbing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionSpanEntry {
    pub span_id: u64,
    pub macro_phase: String,
    pub chosen_mark: String,
    pub causal_delta: String,
    pub dirty_multiradix_cells: u32,
}

/// Read-only Studio inspector state for 5-Domain `ShadowEcsWorld`, `[A#]` affordances,
/// `TrustLevel` priors, `PrimingTier`, and Action-Span scrubbing (`PROP-STUDIO-ECS-INSPECTOR-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShadowEcsInspectorState {
    pub lexicon_path_input: String,
    pub workspace_id: String,
    pub priming_tier: String,
    pub macro_phase: String,
    pub topology_label: String,
    pub entity_count: usize,
    pub dual_plane_nodes: usize,
    pub recheck_nodes: usize,
    pub keep_out_nodes: usize,
    pub active_affordances: Vec<String>,
    pub prior_trust_summary: String,
    pub spans: Vec<ActionSpanEntry>,
    pub span_cursor: usize,
    pub last_status: Option<String>,
}

impl Default for ShadowEcsInspectorState {
    fn default() -> Self {
        Self {
            lexicon_path_input: "games/w101/lexicon.json".to_string(),
            workspace_id: "w101".to_string(),
            priming_tier: "Tier1FullPrimed".to_string(),
            macro_phase: "Unknown".to_string(),
            topology_label: "Unknown / Unknown".to_string(),
            entity_count: 0,
            dual_plane_nodes: 0,
            recheck_nodes: 0,
            keep_out_nodes: 0,
            active_affordances: Vec::new(),
            prior_trust_summary: "total=0 verified=0 stale=0 quarantined=0".to_string(),
            spans: Vec::new(),
            span_cursor: 0,
            last_status: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BuildSpecVisualizerState {
    pub loaded_specs: Vec<maelstrom_core::universal_goal::BuildSpec>,
    pub selected_spec_id: Option<String>,
    pub last_portfolio_summary: Option<String>,
}

/// Directed edge in a [`maelstrom_core::universal_goal::BuildSpec`] phase & recovery DAG (`ROADMAP` O3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildSpecPhaseDagEdge {
    /// Upstream phase identifier (or `"*"` for global failure-mode triggers).
    pub from_phase: String,
    /// Downstream phase or recovery verb node.
    pub to_node: String,
    /// Transition predicate or postcondition label.
    pub edge_label: String,
    /// `true` when this edge represents a `failure_modes` recovery arc rather than nominal progression.
    pub is_recovery_arc: bool,
}

/// One card entry inside `games/<slug>/decks.json` (`ROADMAP` O3.2 visual editor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackDeckEntrySpec {
    /// Stable entry ID (`"mc.walk"`).
    #[serde(rename = "EntryId")]
    pub entry_id: String,
    /// Human-readable card label (`"Move Forward"`).
    #[serde(rename = "Label")]
    pub label: String,
    /// Optional nested `DeckId` call (mutually exclusive with `leaf_action_id`).
    #[serde(rename = "SubDeckId")]
    pub sub_deck_id: Option<String>,
    /// Optional bound manifest function/slot ID (mutually exclusive with `sub_deck_id`).
    #[serde(rename = "LeafActionId")]
    pub leaf_action_id: Option<String>,
    /// Deterministic cost weight (`>= 0`).
    #[serde(rename = "CostUnits")]
    pub cost_units: u32,
}

/// Top-level deck object inside `games/<slug>/decks.json` (`ROADMAP` O3.2 visual editor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackDeckSpec {
    /// Canonical deck identifier (`"deck.approach"`).
    #[serde(rename = "DeckId")]
    pub deck_id: String,
    /// Display title.
    #[serde(rename = "Title")]
    pub title: String,
    /// Ordered card/sub-deck entries.
    #[serde(rename = "Entries")]
    pub entries: Vec<PackDeckEntrySpec>,
}

/// Interactive Studio state for `BuildSpec` phase DAG inspection and `DeckCard` editing (`ROADMAP` O3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckAuthoringWorkbenchState {
    /// Workspace root containing `<slug>/manifest.json` and `<slug>/decks.json`.
    pub games_root_input: String,
    /// Active workspace slug (`"minecraft"`, `"w101"`, `"dodge"`).
    pub workspace_slug_input: String,
    /// Loaded `decks.json` definitions for the active workspace.
    pub loaded_decks: Vec<PackDeckSpec>,
    /// Currently selected `DeckId` in the editor.
    pub selected_deck_id: Option<String>,
    /// Draft `phase_id` for interactive `BuildSpec` step insertion.
    pub draft_phase_id: String,
    /// Draft frozen 12-verb name (`"Observe"`, `"Navigate"`, `"Manipulate"`, `"Verify"`, etc.).
    pub draft_verb_name: String,
    /// Draft `adapter_capability_id` for interactive `BuildSpec` step insertion.
    pub draft_capability_id: String,
    /// Draft `target_label` for interactive `BuildSpec` step insertion.
    pub draft_target_label: String,
    /// Draft `EntryId` for interactive `DeckCard` editing.
    pub draft_entry_id: String,
    /// Draft `Label` for interactive `DeckCard` editing.
    pub draft_entry_label: String,
    /// Draft `LeafActionId` for interactive `DeckCard` editing.
    pub draft_leaf_action_id: String,
    /// Draft `SubDeckId` for interactive `DeckCard` editing.
    pub draft_sub_deck_id: String,
    /// Draft `CostUnits` for interactive `DeckCard` editing.
    pub draft_cost_units: u32,
    /// Computed phase & recovery DAG edges for the currently selected `BuildSpec`.
    pub active_dag_edges: Vec<BuildSpecPhaseDagEdge>,
    /// Last validation or round-trip save status line.
    pub last_status: Option<String>,
}

impl Default for DeckAuthoringWorkbenchState {
    fn default() -> Self {
        Self {
            games_root_input: "games".to_string(),
            workspace_slug_input: "minecraft".to_string(),
            loaded_decks: Vec::new(),
            selected_deck_id: None,
            draft_phase_id: "observe_vitals".to_string(),
            draft_verb_name: "Observe".to_string(),
            draft_capability_id: "vital.health_ratio".to_string(),
            draft_target_label: "hud.hearts".to_string(),
            draft_entry_id: "mc.new_step".to_string(),
            draft_entry_label: "New Verified Step".to_string(),
            draft_leaf_action_id: "Interact".to_string(),
            draft_sub_deck_id: String::new(),
            draft_cost_units: 1,
            active_dag_edges: Vec::new(),
            last_status: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeTimelineItem {
    pub episode_id: String,
    pub workspace_slug: String,
    pub outcome: String,
    pub ach_hypothesis: Option<String>,
    pub pinned_golden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EpisodeTimelineState {
    pub episodes: Vec<EpisodeTimelineItem>,
    pub selected_episode_id: Option<String>,
    pub ghost_ab_divergences: usize,
    #[serde(default)]
    pub ghost_ab_diffs: Vec<GhostAbFrameDiff>,
}

impl Default for StudioShellState {
    fn default() -> Self {
        let (lat, det, nov) = WorkloadPreset::Wizard101Combat.defaults();
        Self {
            active_workspace: None,
            preset: WorkloadPreset::Wizard101Combat,
            latency_strictness: lat,
            determinism_priority: det,
            environment_novelty: nov,
            command_palette_open: false,
            command_query: String::new(),
            commands: vec![
                StudioCommand {
                    id: "workspace.attach".into(),
                    label: "Attach Target Window".into(),
                    shortcut: Some("Ctrl+Shift+A".into()),
                },
                StudioCommand {
                    id: "mode.shadow".into(),
                    label: "Toggle Shadow Mode (Observe Only)".into(),
                    shortcut: Some("Ctrl+Shift+S".into()),
                },
                StudioCommand {
                    id: "scorecard.run".into(),
                    label: "Run Replay Scorecard".into(),
                    shortcut: Some("Ctrl+Shift+R".into()),
                },
                StudioCommand {
                    id: "safety.boss_key".into(),
                    label: "Emergency Stop / Release Lease".into(),
                    shortcut: Some("F12".into()),
                },
                StudioCommand {
                    id: "mpck.verify".into(),
                    label: "Verify & Inspect MPCK Cartridge (.mpck)".into(),
                    shortcut: Some("Ctrl+Shift+M".into()),
                },
                StudioCommand {
                    id: "mpck.inspect_routines".into(),
                    label: "Inspect Cartridge BuildSpecs & Tables (.mpck)".into(),
                    shortcut: None,
                },
                StudioCommand {
                    id: "mpck.invoke_wasm".into(),
                    label: "Invoke Sandboxed Game WASM Sidecar (.mpck)".into(),
                    shortcut: None,
                },
            ],
            input_roll: Vec::new(),
            selected_frame: 0,
            onboarding: OnboardingWizardState::default(),
            draft_manifest_json: r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","archetype":"3d-action"}"#.to_string(),
            draft_manifest_status: None,
            os_capabilities_line: "Native Capabilities: unprobed".to_string(),
            host_data_root_input: String::new(),
            pipe_name: String::new(),
            last_pipe_response: None,
            pending_step_request_id: None,
            pending_step_pipe_name: None,
            pending_step_reconciliation_hold: None,
            pending_step_journal_path: None,
            step_request_seq: 0,
            install_dir_input: "dist/maelstrom-user".to_string(),
            mpck_path_input: "dist/minecraft.mpck".to_string(),
            mpck_status_line: None,
            health_telemetry: RuntimeHealthTelemetry::default(),
            workshop: PackWorkshopState::default(),
            build_spec_view: BuildSpecVisualizerState::default(),
            episode_timeline: EpisodeTimelineState::default(),
            recording_workbench: RecordedEncounterWorkbenchState::default(),
            diego_observer: DiegoObserverPaneState::default(),
            shadow_ecs_inspector: ShadowEcsInspectorState::default(),
            deck_authoring: DeckAuthoringWorkbenchState::default(),
            ux_ring: UserExperienceRing::Player,
            steward_drawer: StewardDrawerState::default(),
        }
    }
}

impl StudioShellState {
    /// Binds a durable pending-step journal path (e.g. `<data_root>/studio-pending-step.toml`)
    /// and reloads any unresolved caller key or reconciliation hold persisted by a prior Studio
    /// process (`STUDIO-KEYED-PIPE`).
    ///
    /// Fails closed on corrupt, truncated, or unsupported-version journal files by entering an
    /// explicit `pending_step_reconciliation_hold` so Studio never silently discards an
    /// unconfirmed step and mints a fresh key.
    pub fn bind_pending_step_journal(
        &mut self,
        path: impl Into<std::path::PathBuf>,
    ) -> Result<Option<String>, String> {
        let path = path.into();
        let tmp = pending_step_tmp_path(&path);
        self.pending_step_journal_path = Some(path.clone());

        let source = if path.exists() {
            Some((path.clone(), false))
        } else if tmp.exists() {
            Some((tmp.clone(), true))
        } else {
            None
        };

        let Some((read_path, from_tmp)) = source else {
            return Ok(self.pending_step_request_id.clone());
        };

        let parsed = std::fs::read_to_string(&read_path)
            .map_err(|e| format!("read {}: {e}", read_path.display()))
            .and_then(|raw| {
                toml::from_str::<PersistedPendingStepKey>(&raw)
                    .map_err(|e| format!("parse {}: {e}", read_path.display()))
            })
            .and_then(|rec| {
                if rec.schema_version != 1 {
                    return Err(format!(
                        "unsupported pending step journal schema_version {}",
                        rec.schema_version
                    ));
                }
                if rec.request_id.trim().is_empty() {
                    return Err("pending step journal has empty request_id".to_string());
                }
                if !self.pipe_name.trim().is_empty()
                    && !rec.pipe_name.trim().is_empty()
                    && self.pipe_name != rec.pipe_name
                {
                    return Err(format!(
                        "pending step key '{}' belongs to pipe '{}', not '{}'",
                        rec.request_id, rec.pipe_name, self.pipe_name
                    ));
                }
                Ok(rec)
            });

        match parsed {
            Ok(rec) => {
                if from_tmp {
                    let _ = std::fs::rename(&tmp, &path);
                } else if tmp.exists() {
                    let _ = std::fs::remove_file(&tmp);
                }
                self.pending_step_request_id = Some(rec.request_id.clone());
                self.pending_step_pipe_name =
                    (!rec.pipe_name.trim().is_empty()).then(|| rec.pipe_name.clone());
                self.pending_step_reconciliation_hold = rec.reconciliation_hold;
                if self.pipe_name.trim().is_empty() && !rec.pipe_name.trim().is_empty() {
                    self.pipe_name = rec.pipe_name;
                }
                Ok(Some(rec.request_id))
            }
            Err(err) => {
                let hold = format!(
                    "corrupt pending step journal ({err}); verify host operations and acknowledge reconciliation"
                );
                self.pending_step_request_id = None;
                self.pending_step_pipe_name = None;
                self.pending_step_reconciliation_hold = Some(hold.clone());
                self.last_pipe_response = Some(format!("reconciliation-hold: {hold}"));
                Err(hold)
            }
        }
    }

    /// Persists or removes the durable pending-step journal at `pending_step_journal_path`.
    fn persist_pending_step_journal(&self) -> Result<(), String> {
        let Some(ref path) = self.pending_step_journal_path else {
            return Ok(());
        };
        let tmp = pending_step_tmp_path(path);
        match &self.pending_step_request_id {
            Some(request_id) => {
                if let Some(parent) = path.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent).map_err(|e| {
                            format!("create pending step dir {}: {e}", parent.display())
                        })?;
                    }
                }
                let rec = PersistedPendingStepKey {
                    schema_version: 1,
                    pipe_name: self.pipe_name.clone(),
                    request_id: request_id.clone(),
                    reconciliation_hold: self.pending_step_reconciliation_hold.clone(),
                };
                let encoded = toml::to_string_pretty(&rec)
                    .map_err(|e| format!("encode pending step journal: {e}"))?;
                {
                    use std::io::Write;
                    let mut f = std::fs::OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(true)
                        .open(&tmp)
                        .map_err(|e| format!("open {}: {e}", tmp.display()))?;
                    f.write_all(encoded.as_bytes())
                        .map_err(|e| format!("write {}: {e}", tmp.display()))?;
                    f.sync_all()
                        .map_err(|e| format!("sync {}: {e}", tmp.display()))?;
                }
                if let Err(first_err) = std::fs::rename(&tmp, path) {
                    if path.exists() {
                        std::fs::remove_file(path)
                            .map_err(|e| format!("replace {}: {e}", path.display()))?;
                        std::fs::rename(&tmp, path).map_err(|e| {
                            format!("rename {} -> {}: {e}", tmp.display(), path.display())
                        })?;
                    } else {
                        return Err(format!(
                            "rename {} -> {}: {first_err}",
                            tmp.display(),
                            path.display()
                        ));
                    }
                }
                Ok(())
            }
            None => {
                for target in [path, &tmp] {
                    match std::fs::remove_file(target) {
                        Ok(()) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(format!("remove {}: {e}", target.display())),
                    }
                }
                Ok(())
            }
        }
    }

    /// Explicitly acknowledges an active reconciliation hold (or pending unconfirmed step) after
    /// the operator verifies the host's operation journal, clearing the retained key and its
    /// durable on-disk journal so a subsequent step may mint a fresh key (`P-23`).
    pub fn acknowledge_step_reconciliation(&mut self) -> Result<Option<String>, String> {
        if self.pending_step_reconciliation_hold.is_none() && self.pending_step_request_id.is_none()
        {
            return Err("no pending step or reconciliation hold to acknowledge".to_string());
        }
        let cleared = self.pending_step_request_id.take();
        self.pending_step_pipe_name = None;
        self.pending_step_reconciliation_hold = None;
        self.persist_pending_step_journal()?;
        let msg = format!(
            "reconciliation acknowledged (cleared_key={})",
            cleared.as_deref().unwrap_or("none")
        );
        self.last_pipe_response = Some(msg);
        Ok(cleared)
    }

    /// Executes one keyed `"step"` over `send`, retaining a stable caller `request_id` across
    /// transport retries and across subsequent manual retries after `TransportUnconfirmed` or
    /// `ReconciliationRequired` (`P-21`).
    ///
    /// When `pending_step_journal_path` is bound, the allocated key is durably written and synced
    /// BEFORE `send` runs so a Studio crash or exit recovers the exact same key on restart.
    /// Clears the pending key and removes the durable journal only on confirmed `Completed` or
    /// `Rejected` replies.
    pub fn step_with_stable_key<F>(
        &mut self,
        max_attempts: usize,
        send: F,
    ) -> Result<maelstrom_platform::deck_pipe_server::KeyedStepOutcome, String>
    where
        F: FnMut(&str) -> Result<String, String>,
    {
        if self.pending_step_request_id.is_none() && self.pending_step_reconciliation_hold.is_some()
        {
            return Err(
                "reconciliation hold active: acknowledge reconciliation before sending a new step"
                    .to_string(),
            );
        }
        if let Some(ref bound_pipe) = self.pending_step_pipe_name {
            if !self.pipe_name.trim().is_empty() && self.pipe_name != *bound_pipe {
                return Err(format!(
                    "pending step key belongs to pipe '{bound_pipe}', not '{}'; switch back or acknowledge reconciliation",
                    self.pipe_name
                ));
            }
        }
        let allocated_fresh = self.pending_step_request_id.is_none();
        let key = if let Some(existing) = self.pending_step_request_id.clone() {
            existing
        } else {
            self.step_request_seq = self.step_request_seq.saturating_add(1);
            // When unpersisted, a counter alone restarts at 1 and the host would answer the old
            // key with an earlier session's result. std's randomly seeded hasher supplies a
            // per-key nonce.
            let nonce = std::hash::BuildHasher::hash_one(
                &std::collections::hash_map::RandomState::new(),
                self.step_request_seq,
            );
            let fresh = format!("studio-step-{nonce:016x}-{}", self.step_request_seq);
            self.pending_step_request_id = Some(fresh.clone());
            self.pending_step_pipe_name =
                (!self.pipe_name.trim().is_empty()).then(|| self.pipe_name.clone());
            if let Err(err) = self.persist_pending_step_journal() {
                self.pending_step_request_id = None;
                self.pending_step_pipe_name = None;
                return Err(format!("persist pending step key before send: {err}"));
            }
            fresh
        };
        let mut send = send;
        let mut lost_reply = false;
        let outcome = maelstrom_platform::deck_pipe_server::execute_keyed_step_with_retry(
            &key,
            max_attempts,
            |payload| {
                let reply = send(payload);
                lost_reply |= reply.is_err();
                reply
            },
        )?;
        match &outcome {
            maelstrom_platform::deck_pipe_server::KeyedStepOutcome::Completed {
                operation_id,
                replayed,
                ..
            } => {
                self.pending_step_request_id = None;
                self.pending_step_pipe_name = None;
                self.pending_step_reconciliation_hold = None;
                self.persist_pending_step_journal()?;
                self.last_pipe_response = Some(format!(
                    "step completed: op={operation_id} replayed={replayed} key={key}"
                ));
            }
            // A refusal of a retry (the host is paused, say) says nothing about whether the
            // earlier send ran, so the key is kept until the operator resolves it.
            maelstrom_platform::deck_pipe_server::KeyedStepOutcome::Rejected { error, .. }
                if !allocated_fresh || lost_reply =>
            {
                let hold = format!("key={key} earlier send unconfirmed, retry refused: {error}");
                self.pending_step_reconciliation_hold = Some(hold.clone());
                self.persist_pending_step_journal()?;
                self.last_pipe_response = Some(format!("reconciliation-required: {hold}"));
            }
            maelstrom_platform::deck_pipe_server::KeyedStepOutcome::Rejected { error, .. } => {
                self.pending_step_request_id = None;
                self.pending_step_pipe_name = None;
                self.pending_step_reconciliation_hold = None;
                self.persist_pending_step_journal()?;
                self.last_pipe_response = Some(format!("step rejected: {error} (key={key})"));
            }
            maelstrom_platform::deck_pipe_server::KeyedStepOutcome::ReconciliationRequired {
                operation_id,
                state,
                error,
                ..
            } => {
                let hold = format!(
                    "key={key} op={} state={}: {error}",
                    operation_id.as_deref().unwrap_or("unknown"),
                    state.as_deref().unwrap_or("unknown")
                );
                self.pending_step_reconciliation_hold = Some(hold.clone());
                self.persist_pending_step_journal()?;
                self.last_pipe_response = Some(format!("reconciliation-required: {hold}"));
            }
            maelstrom_platform::deck_pipe_server::KeyedStepOutcome::TransportUnconfirmed {
                attempts,
                last_error,
                ..
            } => {
                if !allocated_fresh {
                    let _ = self.persist_pending_step_journal();
                }
                self.last_pipe_response = Some(format!(
                    "step unconfirmed after {attempts} attempt(s) (key={key}): {last_error}"
                ));
            }
        }
        Ok(outcome)
    }

    /// Ensures `<data_root>/studio-pending-step.toml` is bound before sending a keyed step from
    /// either the Studio shell pane or `IdeState` (`P-25`).
    ///
    /// Fails closed if another journal path is already bound with an active pending key or
    /// reconciliation hold so changing the data folder never abandons an unresolved step.
    pub fn ensure_pending_step_journal_for_root(
        &mut self,
        data_root: &std::path::Path,
    ) -> Result<Option<String>, String> {
        let expected = data_root.join("studio-pending-step.toml");
        if self.pending_step_journal_path.as_deref() == Some(expected.as_path()) {
            return Ok(self.pending_step_request_id.clone());
        }
        if self.pending_step_journal_path.is_some()
            && (self.pending_step_request_id.is_some()
                || self.pending_step_reconciliation_hold.is_some())
        {
            return Err(format!(
                "cannot switch pending-step journal to {} while an unresolved step or reconciliation hold is active",
                expected.display()
            ));
        }
        self.bind_pending_step_journal(expected)
    }

    /// Configures `host_data_root_input`, derives `pipe_name` for `data_root`, and binds
    /// `<data_root>/studio-pending-step.toml` so any unresolved caller key from a prior session
    /// is recovered immediately (`P-25`).
    pub fn bind_host_data_root(
        &mut self,
        data_root: &std::path::Path,
    ) -> Result<Option<String>, String> {
        let target_pipe = maelstrom_platform::deck_pipe_server::pipe_name_for_root(data_root);
        let expected_journal = data_root.join("studio-pending-step.toml");
        if self.pending_step_journal_path.as_deref() != Some(expected_journal.as_path())
            && (self.pending_step_request_id.is_some()
                || self.pending_step_reconciliation_hold.is_some())
        {
            return Err(format!(
                "cannot switch host data root to {} while an unresolved step or reconciliation hold is active",
                data_root.display()
            ));
        }
        self.host_data_root_input = data_root.display().to_string();
        self.pipe_name = target_pipe;
        self.ensure_pending_step_journal_for_root(data_root)
    }

    /// Executes one keyed `"step"` against `self.pipe_name` for interactive Studio UI controls.
    ///
    /// When `host_data_root_input` is populated, binds `<host_data_root_input>/studio-pending-step.toml`
    /// first so the shell pane button persists and recovers caller keys identically to `IdeState`
    /// (`P-25`).
    pub fn step_host_pipe_for_ui(
        &mut self,
    ) -> Result<maelstrom_platform::deck_pipe_server::KeyedStepOutcome, String> {
        let root_trimmed = self.host_data_root_input.trim().to_string();
        if !root_trimmed.is_empty() {
            let root_path = std::path::Path::new(&root_trimmed);
            if self.pipe_name.trim().is_empty() {
                self.pipe_name =
                    maelstrom_platform::deck_pipe_server::pipe_name_for_root(root_path);
            }
            self.ensure_pending_step_journal_for_root(root_path)?;
        }
        let pipe = self.pipe_name.clone();
        self.step_with_stable_key(3, |payload| Self::send_pipe_command(&pipe, payload))
    }

    /// Parses a `RustJobDeckHost` `"hardware-profile"` JSON response into `health_telemetry`.
    pub fn ingest_hardware_profile_json(&mut self, raw_json: &str) -> bool {
        let Some(parsed) =
            maelstrom_platform::deck_pipe_server::parse_hardware_profile_response(raw_json)
        else {
            return false;
        };
        if !parsed.gpu_name.is_empty() {
            self.health_telemetry.gpu_name = parsed.gpu_name;
        }
        if !parsed.resource_tier.is_empty() {
            self.health_telemetry.resource_tier = parsed.resource_tier;
        }
        self.health_telemetry.target_capture_hz = parsed.target_capture_hz;
        self.health_telemetry.vram_budget_mib = parsed.vram_budget_mib;
        true
    }

    /// Parses a `RustJobDeckHost` `"host-tick"` JSON response into `health_telemetry`.
    pub fn ingest_host_tick_json(&mut self, raw_json: &str) -> bool {
        let Some(parsed) =
            maelstrom_platform::deck_pipe_server::parse_host_tick_health_response(raw_json)
        else {
            return false;
        };
        self.health_telemetry.tick_slack_us = parsed.tick_slack_us;
        self.health_telemetry.late_discards = parsed.late_discards;
        if !parsed.multiview_status.is_empty() {
            self.health_telemetry.multiview_status = parsed.multiview_status;
        }
        self.health_telemetry.pool_reuses = parsed.pool_reuses;
        self.health_telemetry.pool_dropped_frames = parsed.pool_dropped_frames;
        self.health_telemetry.pool_high_water_bytes = parsed.pool_high_water_bytes;
        true
    }

    /// Inspects embedded `BuildSpec`s and SHA-256-pinned domain tables inside `mpck_path` offline.
    pub fn inspect_mpck_routines_offline(&mut self, mpck_path: &str) -> Result<String, String> {
        let routines = maelstrom_platform::mpck_tools::mpck_inspect_routines_file(
            std::path::Path::new(mpck_path),
        )?;
        let line = format!(
            "MPCK Routines OK: build_specs={}, data_tables={}, affordances={}",
            routines.build_specs.len(),
            routines.data_table_digests.len(),
            routines.affordance_rules.len(),
        );
        self.mpck_status_line = Some(line.clone());
        Ok(line)
    }

    /// Executes a SHA-256-verified `.mpck` external WASM sidecar strictly offline via `WasmAdapterHost`.
    pub fn invoke_mpck_wasm_offline(
        &mut self,
        mpck_path: &str,
        workspace_dir: &str,
        blob_id: &str,
        payload: &str,
    ) -> Result<String, String> {
        let out = maelstrom_platform::mpck_tools::mpck_invoke_wasm_sidecar(
            std::path::Path::new(mpck_path),
            std::path::Path::new(workspace_dir),
            blob_id,
            payload.as_bytes(),
            50_000,
        )?;
        let text = String::from_utf8_lossy(&out).into_owned();
        self.mpck_status_line = Some(format!("WASM {blob_id}: {text}"));
        Ok(text)
    }

    /// Compares two `.mpck` cartridges offline and records a concise summary in `workshop.last_diff_summary` (O3.1).
    pub fn diff_mpck_offline(
        &mut self,
        left_path: &str,
        right_path: &str,
    ) -> Result<String, String> {
        let diff = maelstrom_platform::mpck_tools::mpck_diff_files(
            std::path::Path::new(left_path),
            std::path::Path::new(right_path),
        )?;
        let changed_count = [
            diff.identity_changed,
            diff.frozen_changed,
            diff.overlay_changed,
            diff.routines_changed,
            diff.evidence_changed,
            diff.audit_changed,
        ]
        .into_iter()
        .filter(|b| *b)
        .count();
        let summary = format!(
            "MPCK Diff: {} vs {} | changed_blocks={changed_count}",
            diff.left_pack, diff.right_pack,
        );
        self.workshop.last_diff_summary = Some(summary.clone());
        self.mpck_status_line = Some(summary.clone());
        Ok(summary)
    }

    /// Loads `build-specs.json` into `build_spec_view` for interactive phase/step inspection (O3.2).
    pub fn load_build_specs_from_file(&mut self, path: &std::path::Path) -> Result<usize, String> {
        let specs = maelstrom_platform::mpck_tools::load_build_specs_file(path)?;
        let count = specs.len();
        self.build_spec_view.selected_spec_id = specs.first().map(|s| s.spec_id.clone());
        self.build_spec_view.loaded_specs = specs;
        Ok(count)
    }

    /// Validates `build_spec_view.loaded_specs` against `games/<slug>/manifest.json` and writes
    /// `build-specs.json` back to disk (`O3.2` fail-closed authoring).
    pub fn validate_and_save_build_specs_to_workspace(
        &mut self,
        games_dir: &std::path::Path,
        slug: &str,
    ) -> Result<String, String> {
        let path = maelstrom_platform::mpck_tools::validate_and_save_build_specs_to_dir(
            games_dir,
            slug,
            &self.build_spec_view.loaded_specs,
        )?;
        let msg = format!(
            "Saved {} validated BuildSpec(s) to {}",
            self.build_spec_view.loaded_specs.len(),
            path.display()
        );
        self.mpck_status_line = Some(msg.clone());
        Ok(msg)
    }

    /// Appends a [`maelstrom_core::universal_goal::CapabilityStep`] to the specified phase of a
    /// loaded `BuildSpec` ONLY if the resulting spec validates against `manifest`'s declared
    /// functions, facts, and skeleton slots (`O3.2` fail-closed visual editor).
    /// On validation failure, `loaded_specs` is left completely unchanged.
    pub fn add_validated_build_spec_step(
        &mut self,
        spec_id: &str,
        phase_id: &str,
        step: maelstrom_core::universal_goal::CapabilityStep,
        manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
    ) -> Result<usize, String> {
        let Some(spec_idx) = self
            .build_spec_view
            .loaded_specs
            .iter()
            .position(|s| s.spec_id == spec_id)
        else {
            return Err(format!("BuildSpec '{spec_id}' not loaded"));
        };
        let mut candidate = self.build_spec_view.loaded_specs[spec_idx].clone();
        let Some(phase) = candidate.phases.iter_mut().find(|p| p.phase_id == phase_id) else {
            return Err(format!(
                "phase '{phase_id}' not found in BuildSpec '{spec_id}'"
            ));
        };
        phase.steps.push(step);

        let mut bound_caps: Vec<String> = manifest
            .requires_functions
            .keys()
            .chain(manifest.provides_data.keys())
            .chain(manifest.skeleton_slots.keys())
            .cloned()
            .collect();
        bound_caps.sort();
        bound_caps.dedup();
        let validation = candidate.validate(&bound_caps);
        if !validation.ok {
            return Err(format!(
                "BuildSpec '{spec_id}' rejected step: {}",
                validation.errors.join("; ")
            ));
        }
        let step_count = candidate
            .phases
            .iter()
            .find(|p| p.phase_id == phase_id)
            .map(|p| p.steps.len())
            .unwrap_or(0);
        self.build_spec_view.loaded_specs[spec_idx] = candidate;
        Ok(step_count)
    }

    /// Removes the step at `step_index` from `phase_id` of `spec_id`, failing closed if the index
    /// is out of bounds or if removing it would leave the phase with zero steps (`O3.2`).
    pub fn remove_build_spec_step(
        &mut self,
        spec_id: &str,
        phase_id: &str,
        step_index: usize,
    ) -> Result<usize, String> {
        let Some(spec) = self
            .build_spec_view
            .loaded_specs
            .iter_mut()
            .find(|s| s.spec_id == spec_id)
        else {
            return Err(format!("BuildSpec '{spec_id}' not loaded"));
        };
        let Some(phase) = spec.phases.iter_mut().find(|p| p.phase_id == phase_id) else {
            return Err(format!(
                "phase '{phase_id}' not found in BuildSpec '{spec_id}'"
            ));
        };
        if step_index >= phase.steps.len() {
            return Err(format!(
                "step_index {step_index} out of bounds (len={})",
                phase.steps.len()
            ));
        }
        if phase.steps.len() <= 1 {
            return Err(format!(
                "cannot remove last step of phase '{phase_id}' in BuildSpec '{spec_id}'"
            ));
        }
        phase.steps.remove(step_index);
        Ok(phase.steps.len())
    }

    /// Evaluates a `WorkspacePortfolioScheduler` preview in Studio without touching live input (O3.2).
    pub fn evaluate_portfolio_preview(
        &mut self,
        ctx: &maelstrom_core::universal_goal::PortfolioEvalContext,
        candidates: &[maelstrom_core::universal_goal::PortfolioCandidate],
    ) -> String {
        let res =
            maelstrom_core::universal_goal::WorkspacePortfolioScheduler::evaluate(candidates, ctx);
        let summary = match res.selected_goal_id {
            Some(ref gid) => format!(
                "Selected: {gid} ({}) | evaluated={}",
                res.selected_workspace_id.as_deref().unwrap_or("-"),
                res.ranked.len()
            ),
            None => format!("All {} candidates vetoed", res.ranked.len()),
        };
        self.build_spec_view.last_portfolio_summary = Some(summary.clone());
        summary
    }

    /// Opens the `Ctrl+K` Steward drawer, increments `active_attempt_seq`, clears any prior
    /// unaccepted draft, and records `prompt` (`PROP-STUDIO-STEWARD-01`).
    pub fn begin_steward_attempt(&mut self, prompt: impl Into<String>) -> u64 {
        self.steward_drawer.is_open = true;
        self.steward_drawer.active_attempt_seq =
            self.steward_drawer.active_attempt_seq.saturating_add(1);
        self.steward_drawer.prompt_input = prompt.into();
        self.steward_drawer.pending_proposal = None;
        self.steward_drawer.active_attempt_seq
    }

    /// Accepts a [`maelstrom_platform::steward_provider::StewardProposal`] into the `Ctrl+K` drawer
    /// **only** if `proposal.attempt_seq == active_attempt_seq`, enforcing `"Candidate"` ceiling
    /// and dropping stale out-of-order responses (`PROP-STUDIO-STEWARD-01`).
    pub fn ingest_steward_proposal_if_fresh(
        &mut self,
        mut proposal: maelstrom_platform::steward_provider::StewardProposal,
    ) -> bool {
        if proposal.attempt_seq != self.steward_drawer.active_attempt_seq {
            return false;
        }
        proposal.proposal_status = String::from("Candidate");
        self.steward_drawer.status_banner = Some(format!(
            "Candidate proposal ready from {} ({:?})",
            proposal.endpoint_id, proposal.locality
        ));
        self.steward_drawer.pending_proposal = Some(proposal);
        true
    }

    /// Discards any pending `Candidate` Steward proposal without touching workspace files.
    pub fn discard_steward_proposal(&mut self) {
        self.steward_drawer.pending_proposal = None;
        self.steward_drawer.status_banner = Some(String::from("Discarded Steward draft."));
    }

    /// Opens the `Ctrl+Space` "Clip & Talk" composer with auto-attached Dashcam clip and playhead
    /// observation chips (`PROP-VIBE-COMPILER-DIALOGUE-01`).
    pub fn open_clip_and_talk_composer(
        &mut self,
        dashcam_span: Option<(u64, u64)>,
        observation_pin: Option<maelstrom_core::executive_state::ObservationPin>,
    ) {
        self.steward_drawer.is_open = true;
        self.steward_drawer.attached_recording_span = dashcam_span;
        self.steward_drawer.pinned_observation = observation_pin;
    }

    /// Compiles the operator's plain-English prompt + attached recording/observation chips into a
    /// `Candidate` [`maelstrom_core::executive_state::JobCardSpec`] and 4-line `GambitReceipt`.
    pub fn compile_vibe_prompt_in_drawer(
        &mut self,
        natural_intent: impl Into<String>,
        known_tags: &[String],
        max_allowed_detent: u8,
        requested_detent: u8,
        shadow_frames: &[std::collections::BTreeMap<String, f64>],
    ) -> maelstrom_core::executive_state::GambitReceipt {
        let intent_str = natural_intent.into();
        let seq = self.begin_steward_attempt(intent_str.clone());
        let ws = self
            .active_workspace
            .clone()
            .unwrap_or_else(|| String::from("default"));
        let directive = maelstrom_core::executive_state::VibeDirective {
            directive_id: seq,
            workspace_id: ws,
            natural_intent: intent_str,
            attached_recording_span: self.steward_drawer.attached_recording_span,
            player_report_pin: self.steward_drawer.pinned_observation.clone(),
        };
        let (spec, receipt, pins) = maelstrom_core::executive_state::compile_vibe_directive(
            &directive,
            known_tags,
            max_allowed_detent,
            requested_detent,
            shadow_frames,
        );
        self.steward_drawer.active_job_card = Some(spec);
        self.steward_drawer.latest_gambit_receipt = Some(receipt.clone());
        self.steward_drawer.pending_ambiguity_pins = pins;
        receipt
    }

    /// Resolves a `"Show-Me"` 1-click [`maelstrom_core::executive_state::AmbiguityPin`] inside the
    /// drawer and refreshes the 4-line Plain-English `GambitReceipt`.
    pub fn resolve_drawer_ambiguity_pin(
        &mut self,
        pin_id: u64,
        bound_tag: &str,
    ) -> Result<maelstrom_core::executive_state::GambitReceipt, String> {
        let Some(ref mut spec) = self.steward_drawer.active_job_card else {
            return Err(String::from("no active JobCardSpec in Steward drawer"));
        };
        let receipt = maelstrom_core::executive_state::resolve_ambiguity_pin_on_job_card(
            spec,
            &mut self.steward_drawer.pending_ambiguity_pins,
            pin_id,
            bound_tag,
        )?;
        self.steward_drawer.latest_gambit_receipt = Some(receipt.clone());
        Ok(receipt)
    }

    /// Applies an iterative mid-run plain-English adjustment (*"Too timid, push faster"*) onto the
    /// active `JobCardSpec` and updates the `GambitReceipt` live (`PROP-VIBE-COMPILER-DIALOGUE-01`).
    pub fn refine_active_job_card_mid_run(
        &mut self,
        refinement_text: &str,
        known_tags: &[String],
    ) -> Result<maelstrom_core::executive_state::GambitReceipt, String> {
        let Some(ref mut spec) = self.steward_drawer.active_job_card else {
            return Err(String::from("no active JobCardSpec to refine"));
        };
        let (receipt, new_pins) = maelstrom_core::executive_state::apply_vibe_refinement_delta(
            spec,
            refinement_text,
            known_tags,
        )?;
        self.steward_drawer.pending_ambiguity_pins.extend(new_pins);
        self.steward_drawer.latest_gambit_receipt = Some(receipt.clone());
        Ok(receipt)
    }

    /// Reverse Vibe-Coding: synchronizes a manual PLC rung/timer or stance edit made in View B/C
    /// back into the composer's 4-line Plain-English `GambitReceipt` so code, cards, and prose
    /// never drift apart (`PROP-VIBE-COMPILER-DIALOGUE-01`).
    pub fn sync_reverse_vibe_receipt_from_card_edit(
        &mut self,
        edited_spec: maelstrom_core::executive_state::JobCardSpec,
    ) -> maelstrom_core::executive_state::GambitReceipt {
        let receipt = maelstrom_core::executive_state::describe_job_card_in_plain_english(
            &edited_spec,
            0,
            0,
            None,
            Vec::new(),
        );
        self.steward_drawer.active_job_card = Some(edited_spec);
        self.steward_drawer.latest_gambit_receipt = Some(receipt.clone());
        receipt
    }

    /// Emits a real-time operator `DirectorCue` (`Alt+Click` spatial ping, squad bark, or autonomy
    /// leash switch) on the Hypervisor Glass without cancelling `active_job_card`
    /// (`PROP-PROTAGONIST-MCE-01`).
    pub fn apply_studio_director_cue(&mut self, cue: maelstrom_core::gamer_cognition::DirectorCue) {
        if let maelstrom_core::gamer_cognition::DirectorCue::SetAutonomyLeash(tier) = cue {
            self.steward_drawer.autonomy_leash = tier;
        }
        if self.steward_drawer.monologue_stream.len() >= 32 {
            self.steward_drawer.monologue_stream.remove(0);
        }
        self.steward_drawer
            .monologue_stream
            .push(format!("Director cue: {cue:?}"));
    }

    /// Accepts or dismisses a GameMaster [`maelstrom_core::executive_state::EpistemicSideQuest`]
    /// toast card (`quest_id`) on the Glass (`PROP-EPISTEMIC-GAMEMASTER-01`).
    pub fn respond_to_side_quest_toast(
        &mut self,
        quest_id: u64,
        accept: bool,
    ) -> Option<maelstrom_core::executive_state::EpistemicSideQuest> {
        let pos = self
            .steward_drawer
            .pitched_side_quests
            .iter()
            .position(|q| q.quest_id == quest_id)?;
        let quest = self.steward_drawer.pitched_side_quests.remove(pos);
        if self.steward_drawer.monologue_stream.len() >= 32 {
            self.steward_drawer.monologue_stream.remove(0);
        }
        let action_word = if accept { "Accepted" } else { "Declined" };
        self.steward_drawer.monologue_stream.push(format!(
            "{action_word} side-quest #{}: {}",
            quest.quest_id, quest.gm_pitch
        ));
        if accept {
            Some(quest)
        } else {
            None
        }
    }

    /// Populates `episode_timeline` and computes Ghost A/B divergence diffs (O3.3).
    pub fn load_episode_timeline_preview(
        &mut self,
        items: Vec<EpisodeTimelineItem>,
        baseline_roll: &[InputRollEntry],
        candidate_roll: &[InputRollEntry],
    ) -> usize {
        self.episode_timeline.selected_episode_id = items.first().map(|e| e.episode_id.clone());
        self.episode_timeline.episodes = items;
        let diff = Self::diff_input_rolls(baseline_roll, candidate_roll);
        let div_count = diff.iter().filter(|d| d.diverged).count();
        self.episode_timeline.ghost_ab_divergences = div_count;
        self.episode_timeline.ghost_ab_diffs = diff;
        div_count
    }

    /// Read-only preview of a [`maelstrom_core::recording_env::MultiWindowEncounterArbiter`] at
    /// `now_ms` under `mode`. Fails closed on empty arbiters, missing observations, or expired
    /// deadlines; never dispatches physical input or mutates arbiter state.
    pub fn preview_multi_window_arbiter(
        &mut self,
        arbiter: &maelstrom_core::recording_env::MultiWindowEncounterArbiter,
        now_ms: u64,
        mode: maelstrom_core::recording_env::ReplayProviderMode,
    ) -> Result<MultiWindowArbiterPreview, String> {
        let all_obs = arbiter
            .observe_all_windows(now_ms, mode)
            .map_err(|e| format!("observe_all_windows: {e:?}"))?;
        let urgent = arbiter
            .next_urgent_window(now_ms, mode)
            .map_err(|e| format!("next_urgent_window: {e:?}"))?;
        let snap = arbiter.snapshot();
        let mut windows = Vec::with_capacity(all_obs.len());
        for (window_id, obs) in &all_obs {
            let dispatches = snap
                .dispatches_per_window
                .get(window_id)
                .copied()
                .unwrap_or(0);
            windows.push(MultiWindowPreviewRow {
                window_id: window_id.clone(),
                encounter_id: obs.binding.encounter_id.clone(),
                revision: obs.binding.revision,
                interrupt_count: obs.ordered_interrupts.len(),
                legal_candidate_count: obs
                    .legal_action_candidates
                    .iter()
                    .filter(|c| c.legal)
                    .count(),
                dispatches,
                is_active: snap.active_window_id.as_deref() == Some(window_id.as_str()),
            });
        }
        let preview = MultiWindowArbiterPreview {
            observed_time_ms: now_ms,
            active_window_id: snap.active_window_id,
            next_urgent_window_id: urgent.as_ref().map(|s| s.window_id.clone()),
            next_urgent_slack_ms: urgent.as_ref().map(|s| s.slack_ms),
            total_dispatches: snap.total_dispatches,
            windows,
        };
        self.recording_workbench.virtual_time_ms = now_ms;
        self.recording_workbench.last_replay_status = Some(format!(
            "windows={} dispatches={} next={}",
            preview.windows.len(),
            preview.total_dispatches,
            preview.next_urgent_window_id.as_deref().unwrap_or("none")
        ));
        self.recording_workbench.last_preview = Some(preview.clone());
        Ok(preview)
    }

    /// Queries `RustJobDeckHost` `"replay-export-timeline"` over a live named pipe and populates
    /// `episode_timeline` (`O3.3` pipe-backed E2E).
    pub fn fetch_episode_timeline_over_pipe(
        &mut self,
        pipe_name: &str,
        db_path: &str,
        workspace_slug: &str,
        episode_id: &str,
    ) -> Result<usize, String> {
        let escaped_db = db_path.replace('\\', "\\\\").replace('"', "\\\"");
        let req = format!(
            r#"{{"command":"replay-export-timeline","db_path":"{escaped_db}","workspace_slug":"{workspace_slug}","episode_id":"{episode_id}"}}"#
        );
        let resp = Self::send_pipe_command(pipe_name, &req)?;
        let parsed = maelstrom_platform::deck_pipe_server::parse_episode_timeline_response(&resp)
            .ok_or_else(|| format!("invalid replay-export-timeline response: {resp}"))?;
        let items: Vec<EpisodeTimelineItem> = parsed
            .into_iter()
            .map(|ep| EpisodeTimelineItem {
                episode_id: ep.episode_id,
                workspace_slug: ep.workspace_slug,
                outcome: ep.outcome,
                ach_hypothesis: ep.ach_hypothesis,
                pinned_golden: ep.pinned_golden,
            })
            .collect();
        let count = items.len();
        self.episode_timeline.selected_episode_id = items.first().map(|e| e.episode_id.clone());
        self.episode_timeline.episodes = items;
        Ok(count)
    }

    /// Dynamically loads workspace knowledge packs (`world_topology`, `combat_knowledge`,
    /// `quest_anchors`, `activity_catalog`, `fishing_catalog`, `pet_and_chest_catalog`,
    /// `gardening_and_bazaar_catalog`) over the `RustJobDeckHost` named pipe without any
    /// compile-time game crate dependency.
    pub fn load_workspace_knowledge_over_pipe(
        &mut self,
        pipe_name: &str,
        game_id: &str,
        workspace_dir: &str,
    ) -> Result<String, String> {
        let escaped_dir = workspace_dir.replace('\\', "\\\\").replace('"', "\\\"");
        let req = format!(
            r#"{{"command":"data-load-workspace-knowledge","game_id":"{game_id}","workspace_dir":"{escaped_dir}"}}"#
        );
        let resp = Self::send_pipe_command(pipe_name, &req)?;
        self.last_pipe_response = Some(resp.clone());
        Ok(resp)
    }

    /// Queries the host's currently loaded `KnowledgeDomainState` summary over the named pipe.
    pub fn query_knowledge_summary_over_pipe(&mut self, pipe_name: &str) -> Result<String, String> {
        let resp = Self::send_pipe_command(pipe_name, r#"{"command":"data-knowledge-summary"}"#)?;
        self.last_pipe_response = Some(resp.clone());
        Ok(resp)
    }

    /// Runs the host's one-shot `"qualify-pack"` pipeline over the named pipe in `Observe` mode.
    pub fn qualify_pack_over_pipe(
        &mut self,
        pipe_name: &str,
        slug: &str,
        live_observe: bool,
    ) -> Result<String, String> {
        let req = format!(
            r#"{{"command":"qualify-pack","slug":"{slug}","live_observe":{live_observe}}}"#
        );
        let resp = Self::send_pipe_command(pipe_name, &req)?;
        self.last_pipe_response = Some(resp.clone());
        Ok(resp)
    }

    /// Imports a hash-pinned recorded encounter manifest into `RustJobDeckHost` over the named
    /// pipe (`PROP-RECORDING-ENV-01`), verifying asset digests against `recording_dir`.
    pub fn import_recording_env_over_pipe(
        &mut self,
        pipe_name: &str,
        manifest_path: &str,
        recording_dir: &str,
    ) -> Result<String, String> {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let req = format!(
            r#"{{"command":"recording-env-import","manifest_path":"{}","recording_dir":"{}"}}"#,
            esc(manifest_path),
            esc(recording_dir)
        );
        let resp = Self::send_pipe_command(pipe_name, &req)?;
        self.last_pipe_response = Some(resp.clone());
        Ok(resp)
    }

    /// Publishes one deterministic virtual-time observation tick from the host's imported
    /// recorded encounter into `MaelstromDataService` (`replay::*`, `may_dispatch == false`).
    pub fn publish_recording_tick_over_pipe(
        &mut self,
        pipe_name: &str,
        decision_time_ms: u64,
        mode: &str,
    ) -> Result<String, String> {
        let esc_mode = mode.replace('\\', "\\\\").replace('"', "\\\"");
        let req = format!(
            r#"{{"command":"recording-env-publish","decision_time_ms":{decision_time_ms},"mode":"{esc_mode}"}}"#
        );
        let resp = Self::send_pipe_command(pipe_name, &req)?;
        self.last_pipe_response = Some(resp.clone());
        Ok(resp)
    }

    pub fn apply_preset(&mut self, preset: WorkloadPreset) {
        self.preset = preset;
        let (lat, det, nov) = preset.defaults();
        self.latency_strictness = lat;
        self.determinism_priority = det;
        self.environment_novelty = nov;
    }

    pub fn filtered_commands(&self) -> Vec<&StudioCommand> {
        let q = self.command_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.commands.iter().collect();
        }
        self.commands
            .iter()
            .filter(|c| {
                c.label.to_ascii_lowercase().contains(&q) || c.id.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn push_input_roll(&mut self, entry: InputRollEntry) {
        self.input_roll.push(entry);
        self.selected_frame = self.input_roll.len().saturating_sub(1);
    }

    /// Returns all `frame_index` values flagged with a Shadow Mode disagreement bookmark (`PROP-SHADOW-01`).
    pub fn shadow_disagreement_frames(&self) -> Vec<u64> {
        self.input_roll
            .iter()
            .filter(|e| e.shadow_disagreement)
            .map(|e| e.frame_index)
            .collect()
    }

    /// Projects [`maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark`] entries into `input_roll`
    /// and advances `onboarding.shadow_samples_collected`.
    pub fn ingest_shadow_bookmarks(
        &mut self,
        active_card_id: &str,
        bookmarks: &[maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark],
    ) {
        for bm in bookmarks {
            let ts_ms = bm.timestamp_ms.max(0.0) as u64;
            let frame_idx = (ts_ms / 16).max(self.input_roll.len() as u64);
            self.push_input_roll(InputRollEntry {
                frame_index: frame_idx,
                timestamp_ms: ts_ms,
                input_summary: format!("ShadowDelta({:.1}deg)", bm.angular_error_deg),
                drive_mode: "ShadowObserve".to_string(),
                active_card_id: active_card_id.to_string(),
                shadow_disagreement: true,
            });
        }
        self.onboarding.shadow_samples_collected = self
            .onboarding
            .shadow_samples_collected
            .saturating_add(bookmarks.len() as u32);
    }

    /// Computes frame-aligned Differential "Ghost Racing" A/B diffs between a `baseline` and
    /// `candidate` [`InputRollEntry`] trace (`PROP-SCORE-01`).
    pub fn diff_input_rolls(
        baseline: &[InputRollEntry],
        candidate: &[InputRollEntry],
    ) -> Vec<GhostAbFrameDiff> {
        let mut cand_by_frame = std::collections::BTreeMap::new();
        for c in candidate {
            cand_by_frame.insert(c.frame_index, c);
        }
        let mut out = Vec::with_capacity(baseline.len());
        for b in baseline {
            if let Some(c) = cand_by_frame.get(&b.frame_index) {
                let diverged =
                    b.input_summary != c.input_summary || b.active_card_id != c.active_card_id;
                out.push(GhostAbFrameDiff {
                    frame_index: b.frame_index,
                    baseline_input: b.input_summary.clone(),
                    candidate_input: c.input_summary.clone(),
                    baseline_card_id: b.active_card_id.clone(),
                    candidate_card_id: c.active_card_id.clone(),
                    diverged,
                });
            }
        }
        out
    }

    /// Validates an adapter/game-pack `manifest.json` natively in Rust without Python.
    pub fn validate_pack_manifest_json(json: &str) -> Result<String, String> {
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(json)
            .map_err(|e| format!("invalid manifest: {e:?}"))?;
        let warns = manifest.detect_3d_action_keymap_anomalies();
        Ok(format!(
            "valid: {} (pack={}, archetype={:?}, warnings={})",
            manifest.game_id,
            manifest.pack_revision,
            manifest.archetype,
            warns.len()
        ))
    }

    /// Validates and persists a workspace `manifest.json` natively in Rust (replacing Tk Workshop save).
    pub fn save_draft_manifest_to_workspace(
        games_dir: &std::path::Path,
        slug: &str,
        json: &str,
    ) -> Result<std::path::PathBuf, String> {
        if slug.trim().is_empty()
            || slug.contains("..")
            || slug.contains('/')
            || slug.contains('\\')
        {
            return Err("invalid workspace slug".into());
        }
        let _manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(json)
            .map_err(|e| format!("invalid manifest: {e:?}"))?;
        let ws_dir = games_dir.join(slug);
        std::fs::create_dir_all(&ws_dir)
            .map_err(|e| format!("create workspace dir {}: {e}", ws_dir.display()))?;
        let out_path = ws_dir.join("manifest.json");
        std::fs::write(&out_path, json)
            .map_err(|e| format!("write {}: {e}", out_path.display()))?;
        Ok(out_path)
    }

    /// Loads a workspace `manifest.json` natively in Rust (replacing Tk Workshop load).
    pub fn load_draft_manifest_from_workspace(
        games_dir: &std::path::Path,
        slug: &str,
    ) -> Result<String, String> {
        if slug.trim().is_empty()
            || slug.contains("..")
            || slug.contains('/')
            || slug.contains('\\')
        {
            return Err("invalid workspace slug".into());
        }
        let path = games_dir.join(slug).join("manifest.json");
        let raw =
            std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let _ = maelstrom_core::adapter_manifest::AdapterManifest::from_json(&raw)
            .map_err(|e| format!("invalid manifest: {e:?}"))?;
        Ok(raw)
    }

    /// Checks whether a pack manifest is ready for live qualification (`PROP-ATTACH-01`).
    pub fn validate_pack_live_ready(json: &str) -> Result<String, String> {
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(json)
            .map_err(|e| format!("invalid manifest: {e:?}"))?;
        manifest.validate_live_qualification_ready()?;
        Ok(format!(
            "live-ready: {} (fingerprint={:?})",
            manifest.game_id, manifest.game_build_fingerprint
        ))
    }

    /// Verifies a Pure-Rust per-user installation directory (`maelstrom-install.json`).
    pub fn verify_user_install_dir(dir: &std::path::Path) -> Result<String, String> {
        let m = maelstrom_platform::rust_installer::verify_per_user_install(dir)?;
        Ok(format!(
            "verified {} v{} ({} files)",
            m.app_name,
            m.version,
            m.files.len()
        ))
    }

    /// Stages a Pure-Rust per-user installation of the current executable into `dir`.
    pub fn stage_user_install_dir(dir: &std::path::Path) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| format!("resolve current_exe: {e}"))?;
        let name = exe
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("maelstrom-rust-preview.exe");
        let rel = format!("bin/{name}");
        let m = maelstrom_platform::rust_installer::stage_per_user_install(
            &[(exe.as_path(), rel.as_str())],
            dir,
            env!("CARGO_PKG_VERSION"),
        )?;
        Ok(format!(
            "staged {} v{} ({} files)",
            m.app_name,
            m.version,
            m.files.len()
        ))
    }

    /// Uninstalls a Pure-Rust per-user installation from `dir` (preserving `data/`).
    pub fn uninstall_user_install_dir(dir: &std::path::Path) -> Result<String, String> {
        let removed = maelstrom_platform::rust_installer::uninstall_per_user_install(dir)?;
        Ok(format!("uninstalled {} file(s)", removed.len()))
    }

    /// Evaluates a draft `pack.json` against a recorded `session.json` offline (`Observe` only).
    pub fn evaluate_draft_game_pack_offline(
        &mut self,
        pack_path: &str,
        session_path: &str,
    ) -> Result<String, String> {
        let rep = maelstrom_platform::offline_game_pack::evaluate_game_pack(
            std::path::Path::new(pack_path.trim()),
            std::path::Path::new(session_path.trim()),
            None,
        )?;
        let obs = rep
            .get("observations")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let unmatched = rep
            .get("unmatched_observations")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let dispatches = rep.get("dispatches").and_then(|v| v.as_u64()).unwrap_or(0);
        let summary = format!(
            "evaluated draft pack: observations={obs}, unmatched={unmatched}, dispatches={dispatches}"
        );
        self.workshop.last_eval_summary = Some(summary.clone());
        Ok(summary)
    }

    /// Compares two draft `pack.json` versions on the same recorded `session.json` offline.
    pub fn compare_draft_pack_versions_offline(
        &mut self,
        first_path: &str,
        second_path: &str,
        session_path: &str,
    ) -> Result<String, String> {
        let rep = maelstrom_platform::offline_game_pack::compare_pack_versions(
            std::path::Path::new(first_path.trim()),
            std::path::Path::new(second_path.trim()),
            std::path::Path::new(session_path.trim()),
        )?;
        let obs = rep
            .get("observations")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let diff = rep.get("different").and_then(|v| v.as_u64()).unwrap_or(0);
        let summary = format!("compared draft versions: observations={obs}, different={diff}");
        self.workshop.last_eval_summary = Some(summary.clone());
        Ok(summary)
    }

    /// Generates and atomically publishes a synthetic offline Diego demo report (`--diego-report --demo`).
    pub fn publish_diego_demo_report(&mut self, output_path: &str) -> Result<String, String> {
        let srv = maelstrom_platform::data_server::MaelstromDataServer::default();
        let args = vec![
            String::from("--diego-report"),
            String::from("--demo"),
            String::from("--output"),
            output_path.trim().to_string(),
        ];
        let val = maelstrom_platform::offline_diego_tools::run(&args, srv.categorized.modules())
            .ok_or_else(|| String::from("diego-report dispatch unavailable"))??;
        let state = val
            .get("scene")
            .and_then(|s| s.get("state"))
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let summary = format!("published Diego demo report (scene={state}) -> {output_path}");
        self.diego_observer.last_status = Some(summary.clone());
        Ok(summary)
    }

    /// Validates an offline Diego observer report JSON (`--diego-check-report`).
    pub fn check_diego_report_offline(&mut self, report_path: &str) -> Result<String, String> {
        let srv = maelstrom_platform::data_server::MaelstromDataServer::default();
        let args = vec![
            String::from("--diego-check-report"),
            report_path.trim().to_string(),
        ];
        let val = maelstrom_platform::offline_diego_tools::run(&args, srv.categorized.modules())
            .ok_or_else(|| String::from("diego-check-report dispatch unavailable"))??;
        let state = val.get("state").and_then(|v| v.as_str()).unwrap_or("valid");
        let summary = format!("validated Diego report: state={state}");
        self.diego_observer.last_status = Some(summary.clone());
        Ok(summary)
    }

    /// Evaluates one saved PNG frame against a Diego example pack offline (`--diego-observe`).
    pub fn observe_diego_frame_offline(
        &mut self,
        pack_dir: &str,
        frame_path: &str,
    ) -> Result<String, String> {
        let srv = maelstrom_platform::data_server::MaelstromDataServer::default();
        let args = vec![
            String::from("--diego-observe"),
            pack_dir.trim().to_string(),
            frame_path.trim().to_string(),
        ];
        let val = maelstrom_platform::offline_diego_tools::run(&args, srv.categorized.modules())
            .ok_or_else(|| String::from("diego-observe dispatch unavailable"))??;
        let frames = val
            .get("frames")
            .and_then(|v| v.as_array())
            .map(Vec::len)
            .unwrap_or(0);
        let summary = format!("observed {frames} Diego frame(s) offline");
        self.diego_observer.last_status = Some(summary.clone());
        Ok(summary)
    }

    /// Probes native OS perception/input capabilities and updates `os_capabilities_line`.
    pub fn probe_os_capabilities(&mut self) {
        let caps = maelstrom_platform::client_memory::OsPerceptionCapabilities::current();
        self.os_capabilities_line = format!(
            "Native Capabilities: gdi={}, send_input={}, lease={}, wgc={}, ocr={}, wasapi_pid={}",
            caps.gdi_capture,
            caps.send_input_scancode,
            caps.os_input_lease,
            caps.winrt_wgc_wired,
            caps.winrt_ocr_wired,
            caps.wasapi_process_loopback_wired,
        );
    }

    /// Sends one 4-byte LE framed JSON command to a `RustJobDeckHost` named pipe.
    ///
    /// Retries briefly across transient single-instance `CreateNamedPipeW` reopen gaps
    /// (`NotFound` / Win32 `ERROR_PIPE_BUSY` = `231`) so back-to-back UI commands succeed reliably.
    pub fn send_pipe_command(pipe_name: &str, command_json: &str) -> Result<String, String> {
        if pipe_name.trim().is_empty() {
            return Err("pipe_name is empty".into());
        }
        #[cfg(windows)]
        {
            let mut last_err = String::new();
            let mut pipe_opt = None;
            for attempt in 0..20 {
                match std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(pipe_name)
                {
                    Ok(p) => {
                        pipe_opt = Some(p);
                        break;
                    }
                    Err(e) => {
                        last_err = format!("open pipe {pipe_name}: {e}");
                        let transient = e.kind() == std::io::ErrorKind::NotFound
                            || e.raw_os_error() == Some(231);
                        if !transient {
                            break;
                        }
                        if attempt < 19 {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    }
                }
            }
            let mut pipe = pipe_opt.ok_or(last_err)?;
            maelstrom_platform::deck_pipe_server::write_frame(&mut pipe, command_json.as_bytes())?;
            let resp = maelstrom_platform::deck_pipe_server::read_frame(&mut pipe)?;
            String::from_utf8(resp).map_err(|e| format!("utf8 pipe response: {e}"))
        }
        #[cfg(not(windows))]
        {
            let _ = command_json;
            Err("named-pipe client requires Windows".into())
        }
    }

    /// Maps host runtime state to the native Win32 `TrayStatus`.
    pub fn derive_tray_status(
        paused: bool,
        stopped: bool,
        recovery_required: bool,
        observing: bool,
    ) -> maelstrom_platform::tray_host::TrayStatus {
        use maelstrom_platform::tray_host::TrayStatus;
        if recovery_required {
            TrayStatus::RecoveryHold
        } else if stopped {
            TrayStatus::Stopped
        } else if paused {
            TrayStatus::Paused
        } else if observing {
            TrayStatus::Observing
        } else {
            TrayStatus::Idle
        }
    }

    /// Dispatches a JSON command to `self.pipe_name` and records the result in `last_pipe_response`.
    pub fn dispatch_pipe_action(&mut self, command_json: &str) {
        self.last_pipe_response = Some(
            match Self::send_pipe_command(&self.pipe_name, command_json) {
                Ok(r) => r,
                Err(e) => format!("error: {e}"),
            },
        );
    }

    /// Paints the `Ctrl+K` Steward/Vibe drawer chips, grounded ambiguity pins, plain-English
    /// `GambitReceipt` lines and side-quest toasts. Read-only over `StewardDrawerState`; no
    /// inference request, input dispatch or file write occurs here.
    pub fn render_steward_drawer_pane(&self, ui: &mut egui::Ui) {
        let drawer = &self.steward_drawer;
        if !drawer.is_open {
            return;
        }
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label("Steward / Vibe Compiler");
                ui.label(format!("attempt {}", drawer.active_attempt_seq));
            });
            if let Some(banner) = &drawer.status_banner {
                ui.label(banner.as_str());
            }
            let mut chips = Vec::new();
            if let Some((start, end)) = drawer.attached_recording_span {
                chips.push(format!("📼 {start}..{end}"));
            }
            if drawer.pinned_observation.is_some() {
                chips.push("📍 pinned observation".to_string());
            }
            if let Some(card) = &drawer.active_job_card {
                chips.push(format!("🃏 {}", card.target_workspace_id));
            }
            if !chips.is_empty() {
                ui.horizontal(|ui| {
                    for chip in chips {
                        ui.label(chip);
                    }
                });
            }
            for pin in &drawer.pending_ambiguity_pins {
                ui.label(format!("Show-Me: {}", pin.prompt_to_operator));
            }
            if let Some(receipt) = &drawer.latest_gambit_receipt {
                ui.label(format!("Gambit: {:?}", receipt));
            }
            for quest in &drawer.pitched_side_quests {
                ui.label(format!("Side quest: {}", quest.quest_id));
            }
            for line in drawer.monologue_stream.iter().rev().take(4) {
                ui.label(line.as_str());
            }
        });
    }

    /// Renders the 4-zone Obsidian/Cyan Maelstrom Studio dashboard inside an `egui::Ui`.
    pub fn render_studio_shell(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.colored_label(StudioTheme::ACCENT_CYAN, "MAELSTROM STUDIO");
            let tray = Self::derive_tray_status(false, false, false, !self.pipe_name.is_empty());
            ui.label(tray.tooltip());
            if ui.button("60 Hz Kinetic").clicked() {
                self.apply_preset(WorkloadPreset::KineticLoop60Hz);
            }
            if ui.button("W101 Combat").clicked() {
                self.apply_preset(WorkloadPreset::Wizard101Combat);
            }
            if ui.button("Unseen Onboarding").clicked() {
                self.apply_preset(WorkloadPreset::UnseenGameOnboarding);
            }
            if ui.button("Cmd Palette (Ctrl+Shift+P)").clicked() {
                self.command_palette_open = !self.command_palette_open;
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!(
                "Workspace: {} | Onboarding: {:?} | Latency: {} | Determinism: {} | Novelty: {}",
                self.active_workspace.as_deref().unwrap_or("none"),
                self.onboarding.stage,
                self.latency_strictness,
                self.determinism_priority,
                self.environment_novelty
            ));
        });
        if self.command_palette_open {
            ui.group(|ui| {
                ui.text_edit_singleline(&mut self.command_query);
                let labels: Vec<String> = self
                    .filtered_commands()
                    .into_iter()
                    .map(|c| c.label.clone())
                    .collect();
                for lbl in labels {
                    ui.label(lbl);
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(&self.os_capabilities_line);
            if ui.button("Probe OS").clicked() {
                self.probe_os_capabilities();
            }
        });
        ui.horizontal(|ui| {
            ui.label("Data Root:");
            ui.text_edit_singleline(&mut self.host_data_root_input);
            if ui
                .add_enabled(
                    !self.host_data_root_input.trim().is_empty(),
                    egui::Button::new("Bind Data Root"),
                )
                .clicked()
            {
                let root_str = self.host_data_root_input.trim().to_string();
                match self.bind_host_data_root(std::path::Path::new(&root_str)) {
                    Ok(Some(key)) => {
                        self.last_pipe_response =
                            Some(format!("bound data root (recovered pending key={key})"));
                    }
                    Ok(None) => {
                        self.last_pipe_response = Some(format!("bound data root: {root_str}"));
                    }
                    Err(err) => {
                        self.last_pipe_response = Some(format!("bind data root error: {err}"));
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Host Pipe:");
            ui.text_edit_singleline(&mut self.pipe_name);
            if ui.button("Ping Host").clicked() {
                self.dispatch_pipe_action(r#"{"command":"ping"}"#);
            }
            if ui.button("Select Adapter").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"adapter-select","slug":"{slug}"}}"#
                ));
            }
            if ui.button("Onboard Start (Observe)").clicked() {
                let slug = self
                    .active_workspace
                    .clone()
                    .unwrap_or_else(|| "minecraft".to_string());
                let pkt = self.onboarding.build_attach_packet(&slug);
                let cmd = maelstrom_platform::onboard_attach::format_onboard_start_request(&pkt);
                self.dispatch_pipe_action(&cmd);
                if let Some(ref raw) = self.last_pipe_response {
                    if let Some(rep) =
                        maelstrom_platform::onboard_attach::parse_onboard_response_report(raw)
                    {
                        self.onboarding.sync_from_report(&rep);
                    }
                }
            }
            if ui.button("Onboard Stop & Verify").clicked() {
                self.dispatch_pipe_action(r#"{"command":"onboard-stop"}"#);
                if let Some(ref raw) = self.last_pipe_response {
                    if let Some(rep) =
                        maelstrom_platform::onboard_attach::parse_onboard_response_report(raw)
                    {
                        self.onboarding.sync_from_report(&rep);
                    }
                }
            }
            if ui.button("Qualify Pack (Observe)").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("w101");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"qualify-pack","slug":"{slug}","live_observe":false}}"#
                ));
            }
            if ui.button("Acquire Lease").clicked() {
                self.dispatch_pipe_action(
                    r#"{"command":"lease-acquire","owner":"maelstrom-studio"}"#,
                );
            }
            if ui.button("Release Lease").clicked() {
                self.dispatch_pipe_action(r#"{"command":"lease-release"}"#);
            }
            if ui.button("Verify Cleanup").clicked() {
                self.dispatch_pipe_action(r#"{"command":"cleanup-verify"}"#);
            }
            if ui.button("Pause Host").clicked() {
                self.dispatch_pipe_action(r#"{"command":"pause"}"#);
            }
            if ui.button("Resume Host").clicked() {
                self.dispatch_pipe_action(r#"{"command":"resume"}"#);
            }
            if ui.button("Stop Host").clicked() {
                self.dispatch_pipe_action(r#"{"command":"stop"}"#);
            }
            if ui.button("Load Knowledge").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("w101").to_string();
                let pipe = self.pipe_name.clone();
                let ws_dir = format!("games/{slug}");
                match self.load_workspace_knowledge_over_pipe(&pipe, &slug, &ws_dir) {
                    Ok(resp) => self.last_pipe_response = Some(resp),
                    Err(err) => self.last_pipe_response = Some(format!("load-knowledge error: {err}")),
                }
            }
            if ui.button("Knowledge Summary").clicked() {
                let pipe = self.pipe_name.clone();
                match self.query_knowledge_summary_over_pipe(&pipe) {
                    Ok(resp) => self.last_pipe_response = Some(resp),
                    Err(err) => {
                        self.last_pipe_response = Some(format!("knowledge-summary error: {err}"))
                    }
                }
            }
            if ui.button("Preflight Window").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"preflight-window","slug":"{slug}"}}"#
                ));
            }
            if ui.button("Test Sensor (Pipe)").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"evaluate-sensors","slug":"{slug}"}}"#
                ));
            }
            if ui.button("Host Tick").clicked() {
                self.dispatch_pipe_action(r#"{"command":"host-tick"}"#);
            }
            let step_label = if self.pending_step_reconciliation_hold.is_some() {
                "Re-check Held Step"
            } else if self.pending_step_request_id.is_some() {
                "Retry Pending Step"
            } else {
                "Step Host (Keyed)"
            };
            let step_enabled = !self.pipe_name.trim().is_empty()
                && !(self.pending_step_request_id.is_none()
                    && self.pending_step_reconciliation_hold.is_some());
            if ui
                .add_enabled(step_enabled, egui::Button::new(step_label))
                .clicked()
            {
                if let Err(err) = self.step_host_pipe_for_ui() {
                    self.last_pipe_response = Some(format!("step error: {err}"));
                }
            }
            if self.pending_step_reconciliation_hold.is_some() {
                if ui.button("Acknowledge Reconciliation").clicked() {
                    if let Err(err) = self.acknowledge_step_reconciliation() {
                        self.last_pipe_response = Some(format!("acknowledge error: {err}"));
                    }
                }
            }
            if ui.button("Leaf Dry-Run").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"leaf-execute-sequence","slug":"{slug}","actions":["MoveForward"],"dry_run":true}}"#
                ));
            }
            if ui.button("W101 Garden Status").clicked() {
                self.dispatch_pipe_action(r#"{"command":"w101-gardening-status"}"#);
            }
            if ui.button("W101 Fishing Step").clicked() {
                self.dispatch_pipe_action(
                    r#"{"command":"w101-fishing-step","current_energy":50,"max_energy":100,"verified":true}"#,
                );
            }
            if let Some(ref hold) = self.pending_step_reconciliation_hold {
                ui.colored_label(
                    egui::Color32::from_rgb(0xF3, 0x9C, 0x12),
                    format!("Reconciliation Hold: {hold}"),
                );
            } else if let Some(ref key) = self.pending_step_request_id {
                ui.colored_label(
                    StudioTheme::ACCENT_CYAN,
                    format!("Pending Step Key: {key}"),
                );
            }
            if let Some(ref resp) = self.last_pipe_response {
                ui.label(resp);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Manifest JSON:");
            ui.text_edit_singleline(&mut self.draft_manifest_json);
            if ui.button("Validate Pack").clicked() {
                self.draft_manifest_status = Some(
                    match Self::validate_pack_manifest_json(&self.draft_manifest_json) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
            if ui.button("Check Live-Ready").clicked() {
                self.draft_manifest_status = Some(
                    match Self::validate_pack_live_ready(&self.draft_manifest_json) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
            if ui.button("Load Manifest").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                match Self::load_draft_manifest_from_workspace(std::path::Path::new("games"), slug)
                {
                    Ok(raw) => {
                        self.draft_manifest_json = raw;
                        self.draft_manifest_status =
                            Some(format!("loaded: games/{slug}/manifest.json"));
                    }
                    Err(err) => self.draft_manifest_status = Some(err),
                }
            }
            if ui.button("Save Manifest").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.draft_manifest_status = Some(
                    match Self::save_draft_manifest_to_workspace(
                        std::path::Path::new("games"),
                        slug,
                        &self.draft_manifest_json,
                    ) {
                        Ok(p) => format!("saved: {}", p.display()),
                        Err(err) => err,
                    },
                );
            }
            if let Some(ref status) = self.draft_manifest_status {
                ui.label(status);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Install Dir:");
            ui.text_edit_singleline(&mut self.install_dir_input);
            if ui.button("Stage Install").clicked() {
                self.last_pipe_response = Some(
                    match Self::stage_user_install_dir(std::path::Path::new(
                        &self.install_dir_input,
                    )) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
            if ui.button("Verify Install").clicked() {
                self.last_pipe_response = Some(
                    match Self::verify_user_install_dir(std::path::Path::new(
                        &self.install_dir_input,
                    )) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
            if ui.button("Uninstall").clicked() {
                self.last_pipe_response = Some(
                    match Self::uninstall_user_install_dir(std::path::Path::new(
                        &self.install_dir_input,
                    )) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
        });
        if !self.input_roll.is_empty() {
            ui.separator();
            let disagreements = self.shadow_disagreement_frames();
            ui.label(format!(
                "InputRoll Frames: {} | Shadow Disagreement Bookmarks: {}",
                self.input_roll.len(),
                disagreements.len()
            ));
            for entry in self.input_roll.iter().rev().take(4) {
                let color = if entry.shadow_disagreement {
                    StudioTheme::STATUS_WARN
                } else {
                    StudioTheme::STATUS_OK
                };
                ui.colored_label(
                    color,
                    format!(
                        "#{} ({}ms) [{}] {} -> {}",
                        entry.frame_index,
                        entry.timestamp_ms,
                        entry.drive_mode,
                        entry.active_card_id,
                        entry.input_summary
                    ),
                );
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!(
                "Multi-Radix 64x64 Canvas: {}px ViT-16 (4 zones: Lease | Nav/Ternary | Sensors/MCP | PLC/Proposals)",
                maelstrom_core::multi_radix_frame::GRID_SIDE
                    * maelstrom_core::multi_radix_frame::VIT_PATCH_16
            ));
            if ui.button("Sync Multi-Radix Canvas").clicked() {
                self.dispatch_pipe_action(r#"{"command":"multi-radix-canvas","patch_px":16}"#);
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("MPCK Cartridge (.mpck):");
            ui.text_edit_singleline(&mut self.mpck_path_input);
            if ui.button("Verify .mpck").clicked() {
                let allowed = vec![
                    String::from("skeleton_read"),
                    String::from("fact_publish"),
                    String::from("propose_only"),
                ];
                self.mpck_status_line = Some(
                    match maelstrom_platform::mpck_tools::mpck_verify_file(
                        std::path::Path::new(&self.mpck_path_input),
                        &allowed,
                    ) {
                        Ok(rep) => format!(
                            "OK {}@{} stage={} blocks={}",
                            rep.inspection.pack_id,
                            rep.inspection.pack_revision,
                            rep.highest_stage_reached,
                            rep.inspection.blocks.len()
                        ),
                        Err(e) => format!("ERR: {e}"),
                    },
                );
            }
            if ui.button("Pack Workspace .mpck (Pipe)").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                let escaped_out = self
                    .mpck_path_input
                    .replace('\\', "\\\\")
                    .replace('"', "\\\"");
                let cmd = format!(
                    r#"{{"command":"mpck-pack-workspace","slug":"{slug}","output_path":"{escaped_out}"}}"#
                );
                self.dispatch_pipe_action(&cmd);
            }
        });
        if let Some(ref st) = self.mpck_status_line {
            ui.label(st);
        }
        ui.separator();
        ui.collapsing("Pack Workshop, BuildSpec & Episode Timeline (O3)", |ui| {
            ui.horizontal(|ui| {
                ui.label("Diff Target (.mpck):");
                ui.text_edit_singleline(&mut self.workshop.diff_target_path_input);
                if ui.button("Diff .mpck").clicked() {
                    let left = self.mpck_path_input.clone();
                    let right = self.workshop.diff_target_path_input.clone();
                    let _ = self.diff_mpck_offline(&left, &right);
                }
            });
            if let Some(ref summary) = self.workshop.last_diff_summary {
                ui.label(summary);
            }
            ui.horizontal(|ui| {
                ui.label("Draft Pack:");
                ui.text_edit_singleline(&mut self.workshop.draft_pack_path_input);
                ui.label("Session:");
                ui.text_edit_singleline(&mut self.workshop.draft_session_path_input);
                if ui.button("Evaluate Draft Pack").clicked() {
                    let p = self.workshop.draft_pack_path_input.clone();
                    let s = self.workshop.draft_session_path_input.clone();
                    if let Err(err) = self.evaluate_draft_game_pack_offline(&p, &s) {
                        self.workshop.last_eval_summary = Some(format!("ERR: {err}"));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Compare Pack:");
                ui.text_edit_singleline(&mut self.workshop.compare_pack_path_input);
                if ui.button("Compare Versions").clicked() {
                    let p1 = self.workshop.draft_pack_path_input.clone();
                    let p2 = self.workshop.compare_pack_path_input.clone();
                    let s = self.workshop.draft_session_path_input.clone();
                    if let Err(err) = self.compare_draft_pack_versions_offline(&p1, &p2, &s) {
                        self.workshop.last_eval_summary = Some(format!("ERR: {err}"));
                    }
                }
            });
            if let Some(ref ev) = self.workshop.last_eval_summary {
                ui.label(ev);
            }
            ui.label(format!(
                "Loaded BuildSpecs: {} | Selected: {}",
                self.build_spec_view.loaded_specs.len(),
                self.build_spec_view
                    .selected_spec_id
                    .as_deref()
                    .unwrap_or("none"),
            ));
            if let Some(spec) = self.build_spec_view.loaded_specs.iter().find(|s| {
                self.build_spec_view.selected_spec_id.as_deref() == Some(s.spec_id.as_str())
            }) {
                for phase in &spec.phases {
                    ui.label(format!(
                        "  Phase [{}]: {} step(s) -> post: {}",
                        phase.phase_id,
                        phase.steps.len(),
                        phase.postconditions.join(", ")
                    ));
                }
            }
            if let Some(ref p) = self.build_spec_view.last_portfolio_summary {
                ui.label(p);
            }
            ui.label(format!(
                "Episode Timeline: {} episodes | Ghost A/B divergences: {}",
                self.episode_timeline.episodes.len(),
                self.episode_timeline.ghost_ab_divergences,
            ));
            for ep in self.episode_timeline.episodes.iter().take(6) {
                let tag = if ep.pinned_golden {
                    "[GOLDEN]"
                } else {
                    "[EPISODE]"
                };
                let label = format!(
                    "{tag} {} ({}) outcome={} ach={}",
                    ep.episode_id,
                    ep.workspace_slug,
                    ep.outcome,
                    ep.ach_hypothesis.as_deref().unwrap_or("-")
                );
                let selected = self.episode_timeline.selected_episode_id.as_deref()
                    == Some(ep.episode_id.as_str());
                if ui.selectable_label(selected, label).clicked() {
                    self.episode_timeline.selected_episode_id = Some(ep.episode_id.clone());
                }
            }
            for diff in self
                .episode_timeline
                .ghost_ab_diffs
                .iter()
                .filter(|d| d.diverged)
                .take(4)
            {
                ui.colored_label(
                    StudioTheme::STATUS_WARN,
                    format!(
                        "  Ghost A/B #{}: {} != {}",
                        diff.frame_index, diff.baseline_input, diff.candidate_input
                    ),
                );
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Recording Manifest:");
                ui.text_edit_singleline(&mut self.recording_workbench.manifest_path_input);
                ui.label(format!(
                    "t={}ms mode={}",
                    self.recording_workbench.virtual_time_ms, self.recording_workbench.mode_label
                ));
            });
            if let Some(ref st) = self.recording_workbench.last_replay_status {
                ui.label(format!("Replay Workbench: {st}"));
            }
            if let Some(ref prev) = self.recording_workbench.last_preview {
                for row in &prev.windows {
                    let marker = if row.is_active { "*" } else { " " };
                    ui.label(format!(
                        "  {marker} {} enc={} rev={} intr={} legal={} dispatches={}",
                        row.window_id,
                        row.encounter_id,
                        row.revision,
                        row.interrupt_count,
                        row.legal_candidate_count,
                        row.dispatches
                    ));
                }
            }
        });
        ui.collapsing("Diego Observer (Offline Frame & Report Review)", |ui| {
            ui.horizontal(|ui| {
                ui.label("Example Pack Dir:");
                ui.text_edit_singleline(&mut self.diego_observer.pack_dir_input);
                ui.label("Frame PNG:");
                ui.text_edit_singleline(&mut self.diego_observer.frame_path_input);
                if ui.button("Inspect Frame").clicked() {
                    let p = self.diego_observer.pack_dir_input.clone();
                    let f = self.diego_observer.frame_path_input.clone();
                    if let Err(err) = self.observe_diego_frame_offline(&p, &f) {
                        self.diego_observer.last_status = Some(format!("ERR: {err}"));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Report JSON:");
                ui.text_edit_singleline(&mut self.diego_observer.report_path_input);
                if ui.button("Try Demo Report").clicked() {
                    let out = self.diego_observer.report_path_input.clone();
                    if let Err(err) = self.publish_diego_demo_report(&out) {
                        self.diego_observer.last_status = Some(format!("ERR: {err}"));
                    }
                }
                if ui.button("Check Report").clicked() {
                    let r = self.diego_observer.report_path_input.clone();
                    if let Err(err) = self.check_diego_report_offline(&r) {
                        self.diego_observer.last_status = Some(format!("ERR: {err}"));
                    }
                }
            });
            if let Some(ref st) = self.diego_observer.last_status {
                ui.label(st);
            }
        });

        ui.separator();
        self.render_steward_drawer_pane(ui);
        self.render_shadow_ecs_inspector_panel(ui);
        ui.separator();
        self.render_build_spec_dag_and_deck_editor_panel(ui);
    }

    /// Loads a `lexicon.json` offline, synthesizes `[A#]` affordances, audits `ExternalPriorStore`,
    /// projects into `MultiRadixStateFrame`, and appends a scrubbable [`ActionSpanEntry`].
    pub fn inspect_shadow_ecs_offline(
        &mut self,
        lexicon_path: &str,
        world: &maelstrom_core::native_lexicon::ShadowEcsWorld,
        priors: &maelstrom_core::external_prior::ExternalPriorStore,
        priming_tier: maelstrom_core::engine_profiler::PrimingTier,
    ) {
        let summary = world.summary();
        let affordances = world.synthesize_affordances();
        let intent =
            maelstrom_core::native_lexicon::EmulatorBrain::select_intent(world, &affordances);
        let mut frame = maelstrom_core::multi_radix_frame::MultiRadixStateFrame::new();
        let tick = (self.shadow_ecs_inspector.spans.len() as u64) + 1;
        world.project_to_multiradix(tick, &affordances, &mut frame);
        let dirty = frame.popcnt_dirty_ro_cells();

        let prior_sum = priors.summary();
        let recheck_nodes = world
            .query(&maelstrom_core::native_lexicon::EcsQuery::new())
            .into_iter()
            .filter(|n| {
                matches!(
                    n.epistemic_state,
                    maelstrom_core::native_lexicon::NodeEpistemicState::NeedsRecheck { .. }
                )
            })
            .count();
        let keep_out_nodes = world
            .query(&maelstrom_core::native_lexicon::EcsQuery::new())
            .into_iter()
            .filter(|n| n.keep_out)
            .count();

        let st = &mut self.shadow_ecs_inspector;
        st.lexicon_path_input = lexicon_path.to_string();
        st.workspace_id = summary.workspace_id;
        st.priming_tier = format!("{priming_tier:?}");
        st.macro_phase = world.macro_phase.ribbon_name().to_string();
        st.topology_label = format!("{:?} / {:?}", world.topology.space, world.topology.time);
        st.entity_count = summary.entity_count;
        st.dual_plane_nodes = summary.dual_plane_node_count;
        st.recheck_nodes = recheck_nodes;
        st.keep_out_nodes = keep_out_nodes;
        st.active_affordances = affordances
            .iter()
            .map(|a| format!("[A{}] {} -> {}", a.mark_id, a.category_tag, a.target_path))
            .collect();
        st.prior_trust_summary = format!(
            "total={} verified={} unverified_or_stale={} quarantined={}",
            prior_sum.total_priors,
            prior_sum.verified_count,
            prior_sum.unverified_or_stale_count,
            prior_sum.quarantined_count
        );
        st.spans.push(ActionSpanEntry {
            span_id: tick,
            macro_phase: st.macro_phase.clone(),
            chosen_mark: format!("A{} ({})", intent.mark_id, intent.rationale),
            causal_delta: format!(
                "entities={} recheck={} keep_out={}",
                summary.entity_count, recheck_nodes, keep_out_nodes
            ),
            dirty_multiradix_cells: dirty,
        });
        st.span_cursor = st.spans.len().saturating_sub(1);
        st.last_status = Some(format!(
            "inspected {} ({} entities, {} affordances, {} dirty tensor cells)",
            st.workspace_id,
            st.entity_count,
            st.active_affordances.len(),
            dirty
        ));
    }

    /// Loads `lexicon.json` from disk offline and updates `shadow_ecs_inspector`.
    pub fn load_shadow_ecs_lexicon_file(&mut self, lexicon_path: &str) -> Result<String, String> {
        let raw = std::fs::read_to_string(lexicon_path)
            .map_err(|e| format!("read {lexicon_path}: {e}"))?;
        let pack = maelstrom_core::native_lexicon::GameLexiconPack::from_json(&raw)?;
        let world = maelstrom_core::native_lexicon::ShadowEcsWorld::from_pack(&pack)?;
        let priors = maelstrom_core::external_prior::ExternalPriorStore::new();
        let tier = match world.process_mode {
            maelstrom_core::native_lexicon::ProcessAdapterMode::MemoryAndUiTree
            | maelstrom_core::native_lexicon::ProcessAdapterMode::SaveAndPackageOnly => {
                maelstrom_core::engine_profiler::PrimingTier::Tier1FullPrimed
            }
            maelstrom_core::native_lexicon::ProcessAdapterMode::Unsupported => {
                maelstrom_core::engine_profiler::PrimingTier::Tier2SurfacePrimed
            }
        };
        self.inspect_shadow_ecs_offline(lexicon_path, &world, &priors, tier);
        Ok(self
            .shadow_ecs_inspector
            .last_status
            .clone()
            .unwrap_or_default())
    }

    /// Moves the Action-Span Scrubber cursor safely within bounds.
    pub fn scrub_action_span(&mut self, index: usize) -> Option<&ActionSpanEntry> {
        if self.shadow_ecs_inspector.spans.is_empty() {
            return None;
        }
        let clamped = index.min(self.shadow_ecs_inspector.spans.len() - 1);
        self.shadow_ecs_inspector.span_cursor = clamped;
        self.shadow_ecs_inspector.spans.get(clamped)
    }

    /// Renders the read-only Shadow-ECS, `[A#]` affordances, `TrustLevel` priors, and Span Scrubber panel.
    pub fn render_shadow_ecs_inspector_panel(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.label("Shadow-ECS, [A#] Affordances & Action-Span Scrubber (Observe-Only)");
            ui.horizontal(|ui| {
                ui.label("Lexicon:");
                ui.text_edit_singleline(&mut self.shadow_ecs_inspector.lexicon_path_input);
                if ui.button("Inspect Lexicon").clicked() {
                    let path = self.shadow_ecs_inspector.lexicon_path_input.clone();
                    if let Err(err) = self.load_shadow_ecs_lexicon_file(&path) {
                        self.shadow_ecs_inspector.last_status = Some(format!("ERR: {err}"));
                    }
                }
            });
            ui.label(format!(
                "Workspace: {} | Tier: {} | Phase: {} | Topology: {}",
                self.shadow_ecs_inspector.workspace_id,
                self.shadow_ecs_inspector.priming_tier,
                self.shadow_ecs_inspector.macro_phase,
                self.shadow_ecs_inspector.topology_label
            ));
            ui.label(format!(
                "Entities: {} (dual-plane: {}, NeedsRecheck: {}, keep_out: {})",
                self.shadow_ecs_inspector.entity_count,
                self.shadow_ecs_inspector.dual_plane_nodes,
                self.shadow_ecs_inspector.recheck_nodes,
                self.shadow_ecs_inspector.keep_out_nodes
            ));
            ui.label(format!(
                "ExternalPriors: {}",
                self.shadow_ecs_inspector.prior_trust_summary
            ));
            for aff in &self.shadow_ecs_inspector.active_affordances {
                ui.monospace(aff);
            }
            if !self.shadow_ecs_inspector.spans.is_empty() {
                let max_idx = self.shadow_ecs_inspector.spans.len() - 1;
                ui.horizontal(|ui| {
                    if ui.button("< Prev Span").clicked() {
                        let next = self.shadow_ecs_inspector.span_cursor.saturating_sub(1);
                        self.scrub_action_span(next);
                    }
                    ui.label(format!(
                        "Span {}/{}",
                        self.shadow_ecs_inspector.span_cursor + 1,
                        max_idx + 1
                    ));
                    if ui.button("Next Span >").clicked() {
                        let next = (self.shadow_ecs_inspector.span_cursor + 1).min(max_idx);
                        self.scrub_action_span(next);
                    }
                });
                if let Some(span) = self
                    .shadow_ecs_inspector
                    .spans
                    .get(self.shadow_ecs_inspector.span_cursor)
                {
                    ui.monospace(format!(
                        "#{} [{}] -> {} | {} (dirty_cells={})",
                        span.span_id,
                        span.macro_phase,
                        span.chosen_mark,
                        span.causal_delta,
                        span.dirty_multiradix_cells
                    ));
                }
            }
            if let Some(ref st) = self.shadow_ecs_inspector.last_status {
                ui.label(st);
            }
        });
    }

    /// Computes the directed phase-progression & failure-recovery DAG for a `BuildSpec` (`ROADMAP` O3.2).
    #[must_use]
    pub fn compute_build_spec_phase_dag(
        spec: &maelstrom_core::universal_goal::BuildSpec,
    ) -> Vec<BuildSpecPhaseDagEdge> {
        let mut edges = Vec::new();
        for pair in spec.phases.windows(2) {
            let label = if pair[0].postconditions.is_empty() {
                "phase_complete".to_string()
            } else {
                pair[0].postconditions.join(" & ")
            };
            edges.push(BuildSpecPhaseDagEdge {
                from_phase: pair[0].phase_id.clone(),
                to_node: pair[1].phase_id.clone(),
                edge_label: label,
                is_recovery_arc: false,
            });
        }
        if let Some(last) = spec.phases.last() {
            let accept = if spec.acceptance_predicates.is_empty() {
                "accepted".to_string()
            } else {
                spec.acceptance_predicates.join(" & ")
            };
            edges.push(BuildSpecPhaseDagEdge {
                from_phase: last.phase_id.clone(),
                to_node: "ACCEPTANCE_VERIFIED".to_string(),
                edge_label: accept,
                is_recovery_arc: false,
            });
        }
        for fm in &spec.failure_modes {
            edges.push(BuildSpecPhaseDagEdge {
                from_phase: "*".to_string(),
                to_node: format!("recovery:{:?}", fm.recovery_verb),
                edge_label: fm.trigger_predicate.clone(),
                is_recovery_arc: true,
            });
        }
        edges
    }

    /// Refreshes `deck_authoring.active_dag_edges` from the currently selected `BuildSpec`.
    pub fn refresh_selected_build_spec_dag(&mut self) -> usize {
        let spec_opt = self
            .build_spec_view
            .selected_spec_id
            .as_deref()
            .and_then(|id| {
                self.build_spec_view
                    .loaded_specs
                    .iter()
                    .find(|s| s.spec_id == id)
            })
            .or_else(|| self.build_spec_view.loaded_specs.first());
        if let Some(spec) = spec_opt {
            self.deck_authoring.active_dag_edges = Self::compute_build_spec_phase_dag(spec);
        } else {
            self.deck_authoring.active_dag_edges.clear();
        }
        self.deck_authoring.active_dag_edges.len()
    }

    /// Loads and validates `<games_root>/<slug>/decks.json` against `<games_root>/<slug>/manifest.json` (`O3.2`).
    pub fn load_workspace_decks_offline(
        &mut self,
        games_root: &std::path::Path,
        slug: &str,
    ) -> Result<usize, String> {
        let ws_dir = games_root.join(slug);
        let manifest_raw = std::fs::read_to_string(ws_dir.join("manifest.json"))
            .map_err(|e| format!("read manifest.json: {e}"))?;
        let manifest: maelstrom_core::adapter_manifest::AdapterManifest =
            serde_json::from_str(&manifest_raw).map_err(|e| format!("parse manifest.json: {e}"))?;
        let decks_raw = std::fs::read_to_string(ws_dir.join("decks.json"))
            .map_err(|e| format!("read decks.json: {e}"))?;
        let decks: Vec<PackDeckSpec> =
            serde_json::from_str(&decks_raw).map_err(|e| format!("parse decks.json: {e}"))?;
        Self::validate_pack_decks(&decks, &manifest)?;
        let count = decks.len();
        self.deck_authoring.selected_deck_id = decks.first().map(|d| d.deck_id.clone());
        self.deck_authoring.loaded_decks = decks;
        self.deck_authoring.workspace_slug_input = slug.to_string();
        self.deck_authoring.last_status = Some(format!(
            "Loaded {count} validated deck(s) from {}/decks.json",
            ws_dir.display()
        ));
        Ok(count)
    }

    /// Validates `decks` fail-closed against `manifest` (unique IDs, XOR leaf/sub-deck, bound leaf
    /// actions, non-dangling sub-decks, no direct self-recursion, and `keep_out_semantics` block).
    pub fn validate_pack_decks(
        decks: &[PackDeckSpec],
        manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
    ) -> Result<(), String> {
        if decks.is_empty() {
            return Err("decks.json must declare at least one deck".to_string());
        }
        let mut deck_ids = std::collections::BTreeSet::new();
        for d in decks {
            if d.deck_id.trim().is_empty() || !deck_ids.insert(d.deck_id.as_str()) {
                return Err(format!("duplicate or empty DeckId '{}'", d.deck_id));
            }
            if d.entries.is_empty() {
                return Err(format!(
                    "deck '{}' must contain at least one entry",
                    d.deck_id
                ));
            }
        }

        let bound_actions: std::collections::BTreeSet<&str> = manifest
            .requires_functions
            .keys()
            .chain(manifest.skeleton_slots.keys())
            .map(String::as_str)
            .collect();
        let keep_outs: Vec<String> = manifest
            .keep_out_semantics
            .iter()
            .map(|k| k.to_ascii_lowercase())
            .collect();

        for d in decks {
            let mut entry_ids = std::collections::BTreeSet::new();
            for entry in &d.entries {
                if entry.entry_id.trim().is_empty() || !entry_ids.insert(entry.entry_id.as_str()) {
                    return Err(format!(
                        "deck '{}' has duplicate or empty EntryId '{}'",
                        d.deck_id, entry.entry_id
                    ));
                }
                if entry.label.trim().is_empty() {
                    return Err(format!(
                        "deck '{}' entry '{}' label cannot be empty",
                        d.deck_id, entry.entry_id
                    ));
                }
                let sub = entry
                    .sub_deck_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let leaf = entry
                    .leaf_action_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                match (sub, leaf) {
                    (Some(sub_id), None) => {
                        if sub_id == d.deck_id {
                            return Err(format!(
                                "deck '{}' entry '{}' forms a direct self-cycle",
                                d.deck_id, entry.entry_id
                            ));
                        }
                        if !deck_ids.contains(sub_id) {
                            return Err(format!(
                                "deck '{}' entry '{}' references unknown SubDeckId '{sub_id}'",
                                d.deck_id, entry.entry_id
                            ));
                        }
                    }
                    (None, Some(leaf_id)) => {
                        let lower = leaf_id.to_ascii_lowercase();
                        if keep_outs.iter().any(|ko| lower.contains(ko)) {
                            return Err(format!(
                                "deck '{}' entry '{}' touches keep_out action '{leaf_id}'",
                                d.deck_id, entry.entry_id
                            ));
                        }
                        if !bound_actions.contains(leaf_id) {
                            return Err(format!(
                                "deck '{}' entry '{}' references unbound LeafActionId '{leaf_id}'",
                                d.deck_id, entry.entry_id
                            ));
                        }
                    }
                    _ => {
                        return Err(format!(
                            "deck '{}' entry '{}' must set exactly one of SubDeckId or LeafActionId",
                            d.deck_id, entry.entry_id
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Inserts or replaces an entry inside `deck_id` ONLY if the resulting deck list passes
    /// [`Self::validate_pack_decks`] against `manifest` (`O3.2` fail-closed visual authoring).
    pub fn upsert_validated_deck_entry(
        &mut self,
        deck_id: &str,
        entry: PackDeckEntrySpec,
        manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
    ) -> Result<usize, String> {
        let mut candidate = self.deck_authoring.loaded_decks.clone();
        let Some(deck) = candidate.iter_mut().find(|d| d.deck_id == deck_id) else {
            return Err(format!("DeckId '{deck_id}' not loaded"));
        };
        if let Some(existing) = deck
            .entries
            .iter_mut()
            .find(|e| e.entry_id == entry.entry_id)
        {
            *existing = entry;
        } else {
            deck.entries.push(entry);
        }
        Self::validate_pack_decks(&candidate, manifest)?;
        let new_len = candidate
            .iter()
            .find(|d| d.deck_id == deck_id)
            .map(|d| d.entries.len())
            .unwrap_or(0);
        self.deck_authoring.loaded_decks = candidate;
        self.deck_authoring.last_status = Some(format!(
            "Updated deck '{deck_id}' ({new_len} validated entries)"
        ));
        Ok(new_len)
    }

    /// Re-validates `loaded_decks` against `<games_root>/<slug>/manifest.json` and writes pretty
    /// JSON back to `<games_root>/<slug>/decks.json` (`O3.2` round-trip without raw JSON edits).
    pub fn validate_and_save_decks_to_workspace(
        &mut self,
        games_root: &std::path::Path,
        slug: &str,
    ) -> Result<String, String> {
        let ws_dir = games_root.join(slug);
        let manifest_raw = std::fs::read_to_string(ws_dir.join("manifest.json"))
            .map_err(|e| format!("read manifest.json: {e}"))?;
        let manifest: maelstrom_core::adapter_manifest::AdapterManifest =
            serde_json::from_str(&manifest_raw).map_err(|e| format!("parse manifest.json: {e}"))?;
        Self::validate_pack_decks(&self.deck_authoring.loaded_decks, &manifest)?;
        let out_path = ws_dir.join("decks.json");
        let pretty = serde_json::to_string_pretty(&self.deck_authoring.loaded_decks)
            .map_err(|e| format!("serialize decks.json: {e}"))?;
        std::fs::write(&out_path, format!("{pretty}\n"))
            .map_err(|e| format!("write {}: {e}", out_path.display()))?;
        let msg = format!(
            "Saved {} validated deck(s) to {}",
            self.deck_authoring.loaded_decks.len(),
            out_path.display()
        );
        self.deck_authoring.last_status = Some(msg.clone());
        Ok(msg)
    }

    /// Renders the interactive `BuildSpec` Phase DAG visualizer and fail-closed `DeckCard` editor (`ROADMAP` O3.2).
    pub fn render_build_spec_dag_and_deck_editor_panel(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.label("BuildSpec Phase DAG & DeckCard Interactive Editor (O3.2 Fail-Closed)");
            ui.horizontal(|ui| {
                ui.label("Games Root:");
                ui.text_edit_singleline(&mut self.deck_authoring.games_root_input);
                ui.label("Slug:");
                ui.text_edit_singleline(&mut self.deck_authoring.workspace_slug_input);
                if ui.button("Load Decks & DAG").clicked() {
                    let root = std::path::PathBuf::from(&self.deck_authoring.games_root_input);
                    let slug = self.deck_authoring.workspace_slug_input.clone();
                    let _ =
                        self.load_build_specs_from_file(&root.join(&slug).join("build-specs.json"));
                    self.refresh_selected_build_spec_dag();
                    if let Err(err) = self.load_workspace_decks_offline(&root, &slug) {
                        self.deck_authoring.last_status = Some(format!("ERR: {err}"));
                    }
                }
                if ui.button("Save Validated Decks").clicked() {
                    let root = std::path::PathBuf::from(&self.deck_authoring.games_root_input);
                    let slug = self.deck_authoring.workspace_slug_input.clone();
                    if let Err(err) = self.validate_and_save_decks_to_workspace(&root, &slug) {
                        self.deck_authoring.last_status = Some(format!("ERR: {err}"));
                    }
                }
            });

            if !self.deck_authoring.active_dag_edges.is_empty() {
                ui.label(format!(
                    "Phase DAG Edges ({}):",
                    self.deck_authoring.active_dag_edges.len()
                ));
                for edge in self.deck_authoring.active_dag_edges.iter().take(8) {
                    let prefix = if edge.is_recovery_arc {
                        "[RECOVERY]"
                    } else {
                        "[DAG]"
                    };
                    ui.label(format!(
                        "  {prefix} {} --[{}]--> {}",
                        edge.from_phase, edge.edge_label, edge.to_node
                    ));
                }
            }

            ui.horizontal(|ui| {
                ui.label("EntryId:");
                ui.text_edit_singleline(&mut self.deck_authoring.draft_entry_id);
                ui.label("Label:");
                ui.text_edit_singleline(&mut self.deck_authoring.draft_entry_label);
                ui.label("LeafAction:");
                ui.text_edit_singleline(&mut self.deck_authoring.draft_leaf_action_id);
                if ui.button("Upsert Validated Card").clicked() {
                    let root = std::path::PathBuf::from(&self.deck_authoring.games_root_input);
                    let slug = self.deck_authoring.workspace_slug_input.clone();
                    let manifest_res =
                        std::fs::read_to_string(root.join(&slug).join("manifest.json"))
                            .map_err(|e| e.to_string())
                            .and_then(|raw| {
                                serde_json::from_str::<
                                    maelstrom_core::adapter_manifest::AdapterManifest,
                                >(&raw)
                                .map_err(|e| e.to_string())
                            });
                    match (self.deck_authoring.selected_deck_id.clone(), manifest_res) {
                        (Some(deck_id), Ok(manifest)) => {
                            let sub = (!self.deck_authoring.draft_sub_deck_id.trim().is_empty())
                                .then(|| self.deck_authoring.draft_sub_deck_id.trim().to_string());
                            let leaf =
                                (!self.deck_authoring.draft_leaf_action_id.trim().is_empty()).then(
                                    || self.deck_authoring.draft_leaf_action_id.trim().to_string(),
                                );
                            let entry = PackDeckEntrySpec {
                                entry_id: self.deck_authoring.draft_entry_id.trim().to_string(),
                                label: self.deck_authoring.draft_entry_label.trim().to_string(),
                                sub_deck_id: sub,
                                leaf_action_id: leaf,
                                cost_units: self.deck_authoring.draft_cost_units,
                            };
                            if let Err(err) =
                                self.upsert_validated_deck_entry(&deck_id, entry, &manifest)
                            {
                                self.deck_authoring.last_status = Some(format!("REJECTED: {err}"));
                            }
                        }
                        (None, _) => {
                            self.deck_authoring.last_status = Some("ERR: no deck selected".into());
                        }
                        (_, Err(e)) => {
                            self.deck_authoring.last_status = Some(format!("ERR: {e}"));
                        }
                    }
                }
            });

            if let Some(ref st) = self.deck_authoring.last_status {
                ui.label(st);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_shell_filters_command_palette_applies_presets_and_tracks_input_roll() {
        let mut shell = StudioShellState::default();
        shell.apply_preset(WorkloadPreset::KineticLoop60Hz);
        assert_eq!(shell.latency_strictness, 95);

        shell.command_query = "shadow".into();
        let hits = shell.filtered_commands();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "mode.shadow");

        shell.command_query = "mpck".into();
        let mpck_hits = shell.filtered_commands();
        assert_eq!(mpck_hits.len(), 3);
        assert_eq!(mpck_hits[0].id, "mpck.verify");
        assert_eq!(mpck_hits[1].id, "mpck.inspect_routines");
        assert_eq!(mpck_hits[2].id, "mpck.invoke_wasm");

        shell.push_input_roll(InputRollEntry {
            frame_index: 42,
            timestamp_ms: 700,
            input_summary: "W+MouseDx(4)".into(),
            drive_mode: "Go".into(),
            active_card_id: "mc.walk_tree".into(),
            shadow_disagreement: true,
        });
        assert_eq!(shell.selected_frame, 0);
        assert!(shell.input_roll[0].shadow_disagreement);
        assert_eq!(shell.shadow_disagreement_frames(), vec![42]);

        // Ghost Racing A/B diff & ShadowDisagreementBookmark ingestion
        let mut cand_entry = shell.input_roll[0].clone();
        cand_entry.input_summary = "W+MouseDx(0)".into();
        let ab = StudioShellState::diff_input_rolls(&shell.input_roll, &[cand_entry]);
        assert_eq!(ab.len(), 1);
        assert!(ab[0].diverged);

        shell.ingest_shadow_bookmarks(
            "mc.walk_tree",
            &[maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark {
                timestamp_ms: 960.0,
                predicted_heading_rad: 0.0,
                human_heading_rad: 0.8,
                angular_error_deg: 45.8,
            }],
        );
        assert_eq!(shell.shadow_disagreement_frames().len(), 2);

        // 5-Minute Onboarding wizard progression
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::AttachWindow); // gated on attached_exe
        shell.onboarding.attached_exe = Some("Minecraft.Windows.exe".into());
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::PickArchetypePreset);
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::ShadowModeGrounding);
        shell.onboarding.shadow_samples_collected = 12;
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::DryRunVerify);
        shell.onboarding.dry_run_passed = true;
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::Completed);

        // AttachPacket & host report synchronization
        let mut wiz = OnboardingWizardState::default();
        wiz.attached_exe = Some("WizardGraphicalClient.exe".into());
        let pkt = wiz.build_attach_packet("w101");
        assert!(pkt.validate().is_ok());
        assert_eq!(
            pkt.mode,
            maelstrom_core::onboard_packet::OnboardPermissionMode::Observe
        );
        let done_rep = maelstrom_core::onboard_packet::OnboardSessionReport {
            slug: "w101".into(),
            mode: maelstrom_core::onboard_packet::OnboardPermissionMode::Observe,
            profile: maelstrom_core::onboard_packet::OnboardRunProfile::DryRun,
            disposition: maelstrom_core::onboard_packet::OnboardTerminalDisposition::Complete,
            resolved_hwnd: Some(0x1234),
            resolved_pid: Some(777),
            build_fingerprint: Some("w101-r13".into()),
            live_ready: true,
            wgc_capture_opened: false,
            hud_roi_count: 2,
            sensor_health_count: 2,
            candidate_bindings: 1,
            unbound_entities: Vec::new(),
            autofill_patch_set_digest: Some("abcd".into()),
            repeated_sequences: Vec::new(),
            cleanup_verified: true,
            audit_tip_hash: Some("tip".into()),
            block_reason: None,
        };
        wiz.sync_from_report(&done_rep);
        assert_eq!(wiz.stage, OnboardingStage::Completed);
        assert!(wiz.dry_run_passed);

        let ok = StudioShellState::validate_pack_manifest_json(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","archetype":"3d-action"}"#,
        )
        .expect("valid manifest");
        assert!(ok.contains("minecraft"));
        assert!(StudioShellState::validate_pack_manifest_json("{bad").is_err());

        // Live-ready check fails closed on missing/"auto" fingerprint and passes on pinned fingerprint.
        assert!(StudioShellState::validate_pack_live_ready(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"auto"}"#,
        )
        .is_err());
        let live_ok = StudioShellState::validate_pack_live_ready(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"mc-1.21.4-sha256:abc"}"#,
        )
        .expect("pinned fingerprint");
        assert!(live_ok.contains("live-ready"));

        shell.probe_os_capabilities();
        assert!(shell.os_capabilities_line.contains("send_input="));
        assert!(StudioShellState::send_pipe_command("", r#"{"command":"ping"}"#).is_err());

        use maelstrom_platform::tray_host::TrayStatus;
        assert_eq!(
            StudioShellState::derive_tray_status(false, false, true, true),
            TrayStatus::RecoveryHold
        );
        assert_eq!(
            StudioShellState::derive_tray_status(true, true, false, false),
            TrayStatus::Stopped
        );
        assert_eq!(
            StudioShellState::derive_tray_status(false, false, false, true),
            TrayStatus::Observing
        );

        // Studio inspects real games/w101 BuildSpecs and invokes sandboxed WASM sidecars offline.
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root");
        let games_dir = repo_root.join("games");
        let studio_tmp =
            std::env::temp_dir().join(format!("maelstrom-ide-mpck-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&studio_tmp);
        let w101_mpck = studio_tmp.join("studio_w101.mpck");
        maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
            &games_dir,
            "w101",
            &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec {
                pack_id: "studio-w101".into(),
                external_sidecars: vec![maelstrom_platform::mpck_tools::WorkspaceSidecarInput {
                    blob_id: "wasm.w101_fetch_quest".into(),
                    relative_path: "sidecars/w101_fetch_quest_planner.wat".into(),
                    license_spdx: "MIT".into(),
                }],
                ..Default::default()
            },
            &w101_mpck,
        )
        .expect("compile studio w101 mpck");
        let routines_summary = shell
            .inspect_mpck_routines_offline(&w101_mpck.to_string_lossy())
            .expect("inspect routines");
        assert!(routines_summary.contains("build_specs=2"));
        let wasm_out = shell
            .invoke_mpck_wasm_offline(
                &w101_mpck.to_string_lossy(),
                &games_dir.join("w101").to_string_lossy(),
                "wasm.w101_fetch_quest",
                r#"{"window_focused":false}"#,
            )
            .expect("invoke w101 wasm from Studio");
        assert!(wasm_out.contains("FocusLost"), "{wasm_out}");
        let _ = std::fs::remove_dir_all(&studio_tmp);
    }

    #[cfg(windows)]
    #[test]
    fn studio_shell_talks_to_rust_job_deck_host_over_windows_named_pipe() {
        use maelstrom_platform::deck_pipe_server::{
            serve_single_named_pipe_request, RustJobDeckHost,
        };
        use std::thread;

        let tmp = std::env::temp_dir().join(format!("maelstrom-ide-pipe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let pipe = format!(r"\\.\pipe\maelstrom-ide-e2e-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server_dir = tmp.clone();

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut host =
                    RustJobDeckHost::open(&server_dir, None, None, 10).expect("open host");
                let _ = ready_tx.send(());
                serve_single_named_pipe_request(&server_pipe, |req| host.handle_command(req, 11))
            })
            .expect("spawn server");
        let _ = ready_rx.recv_timeout(std::time::Duration::from_secs(5));

        let mut resp = Err("not connected".to_string());
        for _ in 0..25 {
            resp = StudioShellState::send_pipe_command(&pipe, r#"{"command":"capabilities"}"#);
            if resp.is_ok() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        if resp.is_err() {
            let srv = handle.join();
            panic!("studio pipe failed: client={resp:?}, server={srv:?}");
        }
        let body = resp.expect("studio pipe response");
        assert!(body.contains("rust-job-deck-host"));
        assert!(body.contains("leaf-execute-sequence"));
        assert!(body.contains("w101-fishing-step"));

        handle.join().unwrap().expect("server ok");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn studio_workshop_buildspec_and_episode_timeline_work_offline() {
        let mut shell = StudioShellState::default();
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo root");

        // O3.2: Load real games/minecraft/build-specs.json and evaluate a preview portfolio.
        let mc_specs_path = repo_root
            .join("games")
            .join("minecraft")
            .join("build-specs.json");
        let loaded = shell
            .load_build_specs_from_file(&mc_specs_path)
            .expect("load mc build-specs");
        assert_eq!(loaded, 1);
        assert_eq!(
            shell.build_spec_view.selected_spec_id.as_deref(),
            Some("mc.redstone_wheat_farm.v1")
        );

        // O3.2 fail-closed save: valid spec saves cleanly, unbound capability is rejected before write.
        let save_tmp =
            std::env::temp_dir().join(format!("maelstrom-o3-save-{}", std::process::id()));
        let mc_tmp = save_tmp.join("minecraft");
        let _ = std::fs::create_dir_all(&mc_tmp);
        std::fs::copy(
            repo_root
                .join("games")
                .join("minecraft")
                .join("manifest.json"),
            mc_tmp.join("manifest.json"),
        )
        .expect("copy mc manifest");
        let saved = shell
            .validate_and_save_build_specs_to_workspace(&save_tmp, "minecraft")
            .expect("save valid build-specs");
        assert!(saved.contains("Saved 1 validated BuildSpec"));
        shell.build_spec_view.loaded_specs[0].phases[0].steps[0].adapter_capability_id =
            "UnboundMagicAction".into();
        let err = shell
            .validate_and_save_build_specs_to_workspace(&save_tmp, "minecraft")
            .expect_err("unbound capability must fail closed");
        assert!(err.contains("UnboundMagicAction"));
        let _ = std::fs::remove_dir_all(&save_tmp);

        let portfolio_msg = shell.evaluate_portfolio_preview(
            &maelstrom_core::universal_goal::PortfolioEvalContext {
                now_ms: 1_000,
                active_lease_owner: None,
                safety_veto_active: false,
                recovery_hold_active: false,
            },
            &[],
        );
        assert!(portfolio_msg.contains("0 candidates vetoed"));

        // O3.1: Pack two real cartridges and diff them offline from Studio.
        let tmp = std::env::temp_dir().join(format!("maelstrom-o3-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let mc_mpck = tmp.join("mc.mpck");
        let dodge_mpck = tmp.join("dodge.mpck");
        let games_dir = repo_root.join("games");
        maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
            &games_dir,
            "minecraft",
            &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec::default(),
            &mc_mpck,
        )
        .expect("pack mc");
        maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
            &games_dir,
            "dodge",
            &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec::default(),
            &dodge_mpck,
        )
        .expect("pack dodge");
        let diff_msg = shell
            .diff_mpck_offline(&mc_mpck.to_string_lossy(), &dodge_mpck.to_string_lossy())
            .expect("diff mpck");
        assert!(diff_msg.contains("mc-starter-v0.2.0"));
        assert!(diff_msg.contains("dodge-starter-v0.1.0"));
        assert!(diff_msg.contains("changed_blocks="));
        let _ = std::fs::remove_dir_all(&tmp);

        // O3.3: Populate Episode Timeline + Ghost A/B diff count.
        let base = vec![InputRollEntry {
            frame_index: 1,
            timestamp_ms: 16,
            input_summary: "W".into(),
            drive_mode: "Go".into(),
            active_card_id: "mc.walk".into(),
            shadow_disagreement: false,
        }];
        let mut cand = base.clone();
        cand[0].input_summary = "A".into();
        let divs = shell.load_episode_timeline_preview(
            vec![EpisodeTimelineItem {
                episode_id: "ep_o3".into(),
                workspace_slug: "minecraft".into(),
                outcome: "Success".into(),
                ach_hypothesis: None,
                pinned_golden: true,
            }],
            &base,
            &cand,
        );
        assert_eq!(divs, 1);
        assert_eq!(shell.episode_timeline.episodes.len(), 1);

        // O3.3: Verify parse_episode_timeline_response roundtrip into EpisodeTimelineItem.
        let timeline_json = r#"{"ok":true,"episodes":[{"episode_id":"ep_pipe_1","workspace_slug":"w101","outcome":"Success","ach_hypothesis":null,"pinned_golden":true}]}"#;
        let parsed =
            maelstrom_platform::deck_pipe_server::parse_episode_timeline_response(timeline_json)
                .expect("parse timeline");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].episode_id, "ep_pipe_1");
        assert!(parsed[0].pinned_golden);
    }

    #[cfg(windows)]
    #[test]
    fn studio_shell_fetches_episode_timeline_from_real_rust_host_over_named_pipe() {
        use maelstrom_platform::deck_pipe_server::{
            serve_single_named_pipe_request, RustJobDeckHost,
        };
        use std::thread;

        let tmp = std::env::temp_dir().join(format!(
            "maelstrom-ide-timeline-pipe-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let db_path = tmp.join("replay.db");
        {
            let store = maelstrom_platform::replay_index::ReplayIndexStore::open(&db_path)
                .expect("open replay store");
            store
                .upsert_episode(
                    "minecraft",
                    &maelstrom_core::repro_bundle::EpisodeProvenanceHeader {
                        episode_id: "ep_studio_e2e".into(),
                        pack_version: "0.2.0".into(),
                        game_build: "1.21".into(),
                        lighting_regime: "day".into(),
                        p99_latency_ms: 14.0,
                        outcome: maelstrom_core::repro_bundle::EpisodeOutcome::Success,
                        bytes: 2048,
                        last_accessed_ms: 5_000,
                        pinned_golden: true,
                    },
                    None,
                )
                .expect("seed episode");
        }

        let pipe = format!(r"\\.\pipe\maelstrom-ide-timeline-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server_dir = tmp.clone();
        let server_db = db_path.clone();

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut host = RustJobDeckHost::open(&server_dir, None, Some(server_db), 10)
                    .expect("open host");
                let _ = ready_tx.send(());
                serve_single_named_pipe_request(&server_pipe, |req| host.handle_command(req, 12))
            })
            .expect("spawn server");
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("timeline pipe server ready");

        let db_str = db_path.to_string_lossy().into_owned();
        let mut shell = StudioShellState::default();
        let mut fetched = Err("not connected".to_string());
        for _ in 0..100 {
            fetched = shell.fetch_episode_timeline_over_pipe(
                &pipe,
                &db_str,
                "minecraft",
                "ep_studio_e2e",
            );
            if fetched.is_ok() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        if fetched.is_err() {
            let srv = handle.join();
            panic!("timeline pipe failed: client={fetched:?}, server={srv:?}");
        }
        assert_eq!(fetched.expect("timeline count"), 1);
        assert_eq!(
            shell.episode_timeline.selected_episode_id.as_deref(),
            Some("ep_studio_e2e")
        );
        handle.join().unwrap().expect("server ok");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(windows)]
    #[test]
    fn studio_shell_loads_w101_knowledge_packs_dynamically_over_named_pipe() {
        use maelstrom_platform::deck_pipe_server::{
            serve_single_named_pipe_request, RustJobDeckHost,
        };
        use std::thread;

        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo root");
        let w101_dir = repo_root.join("games").join("w101");

        let tmp = std::env::temp_dir().join(format!(
            "maelstrom-ide-knowledge-pipe-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let pipe = format!(r"\\.\pipe\maelstrom-ide-kn-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server_dir = tmp.clone();

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut host =
                    RustJobDeckHost::open(&server_dir, None, None, 10).expect("open host");
                let _ = ready_tx.send(());
                serve_single_named_pipe_request(&server_pipe, |req| host.handle_command(req, 13))
            })
            .expect("spawn server");
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("kn pipe server ready");

        let mut shell = StudioShellState::default();
        let mut resp = Err("not connected".to_string());
        for _ in 0..100 {
            resp = shell.load_workspace_knowledge_over_pipe(
                &pipe,
                "w101",
                &w101_dir.to_string_lossy(),
            );
            if resp.is_ok() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        let body = resp.expect("knowledge load response");
        assert!(body.contains(r#""ok":true"#), "body={body}");
        assert!(body.contains(r#""loaded_world_topology":true"#));
        assert!(body.contains(r#""loaded_combat_knowledge":true"#));
        assert!(body.contains(r#""loaded_quest_anchors":true"#));
        assert!(body.contains(r#""loaded_activity_catalog":true"#));
        assert!(body.contains(r#""loaded_fishing_catalog":true"#));
        assert!(body.contains(r#""loaded_pet_and_chest_catalog":true"#));
        assert!(body.contains(r#""loaded_gardening_and_bazaar_catalog":true"#));
        handle.join().unwrap().expect("server ok");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn studio_shell_qualifies_w101_pack_over_named_pipe() {
        use maelstrom_platform::deck_pipe_server::{
            serve_single_named_pipe_request, RustJobDeckHost,
        };
        use std::thread;

        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo root");
        let games_dir = repo_root.join("games");

        let tmp =
            std::env::temp_dir().join(format!("maelstrom-ide-qualify-pipe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let pipe = format!(r"\\.\pipe\maelstrom-ide-qp-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server_dir = tmp.clone();

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut host = RustJobDeckHost::open(&server_dir, Some(games_dir), None, 10)
                    .expect("open host");
                let _ = ready_tx.send(());
                serve_single_named_pipe_request(&server_pipe, |req| host.handle_command(req, 13))
            })
            .expect("spawn server");
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("qp pipe server ready");

        let mut shell = StudioShellState::default();
        let mut resp = Err("not connected".to_string());
        for _ in 0..100 {
            resp = shell.qualify_pack_over_pipe(&pipe, "w101", false);
            if resp.is_ok() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        let body = resp.expect("qualify pack response");
        let parsed: serde_json::Value =
            serde_json::from_str(&body).expect("parse qualify pack response");
        assert_eq!(parsed["ok"], serde_json::Value::Bool(true), "body={body}");
        assert_eq!(parsed["slug"], serde_json::json!("w101"), "body={body}");
        assert!(body.contains(r#""mpck-inspect-routines""#), "body={body}");
        handle.join().unwrap().expect("server ok");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn studio_shell_replays_recorded_encounter_over_named_pipe() {
        use maelstrom_core::recording_env::{
            ClockAlignment, FieldProvenance, LegalActionCandidate, NeutralRecordedObservation,
            ObservationBinding, RecordedAssetKind, RecordedAssetRef, RecordedFrameRecord,
            RecordingManifest, ReplayModalityMask, ReplayNamespace, ViewportMetadata,
        };
        use maelstrom_platform::deck_pipe_server::{
            serve_single_named_pipe_request, RustJobDeckHost,
        };
        use std::collections::BTreeMap;
        use std::thread;

        let tmp = std::env::temp_dir().join(format!(
            "maelstrom-ide-recording-pipe-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("create tmp");

        let asset_bytes = br#"{"duel":"night-orb","round":1}"#;
        let asset_file = tmp.join("telemetry_1000.json");
        std::fs::write(&asset_file, asset_bytes).expect("write asset");
        let digest = maelstrom_core::virtual_patch::sha256_hex(asset_bytes);

        let ns = ReplayNamespace::new("studio-rec-01").expect("ns");
        let binding = ObservationBinding {
            target_session_id: "studio-rec-01".to_string(),
            target_window_id: "hwnd-77".to_string(),
            encounter_id: "night-orb-1".to_string(),
            actor_id: "wiz-self".to_string(),
            round: Some(1),
            revision: 1,
            card_instance_id: Some("ctrl-0".to_string()),
        };
        let clock = ClockAlignment {
            source_clock_ms: 1000,
            virtual_time_ms: 1000,
            uncertainty_ms: 2,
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
            legal_action_candidates: vec![LegalActionCandidate {
                action_id: "spell:1:ctrl:0".to_string(),
                label: "Strike".to_string(),
                card_instance_id: Some("ctrl-0".to_string()),
                target_actor_id: Some("boss".to_string()),
                legal: true,
                provenance: FieldProvenance::observed("telemetry", 0, 1.0),
            }],
            ui_tree_nodes: Vec::new(),
            events: Vec::new(),
            field_provenance: BTreeMap::new(),
            raw_unknown_fields: BTreeMap::new(),
        };
        let manifest = RecordingManifest {
            schema_version: 1,
            session_id: "studio-rec-01".to_string(),
            target_window_id: "hwnd-77".to_string(),
            game_id: "wizard101".to_string(),
            viewport: ViewportMetadata {
                width: 1280,
                height: 720,
                dpi: 96,
                build_id: "w101-studio-test".to_string(),
                schema_version: 1,
            },
            assets: vec![RecordedAssetRef {
                asset_id: "tel-0".to_string(),
                relative_path: "telemetry_1000.json".to_string(),
                sha256: digest,
                kind: RecordedAssetKind::TelemetrySnapshot,
                byte_len: asset_bytes.len() as u64,
            }],
            frames: vec![RecordedFrameRecord {
                frame_id: "f-1000".to_string(),
                clock,
                binding,
                asset_ids: vec!["tel-0".to_string()],
                pixel_observation: None,
                ui_tree_observation: None,
                telemetry_observation: Some(obs),
                raw_unknown_fields: BTreeMap::new(),
                scorer_truth: None,
            }],
        };
        let manifest_path = tmp.join("manifest.json");
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
        )
        .expect("write manifest");

        let pipe = format!(r"\\.\pipe\maelstrom-ide-rec-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server_dir = tmp.clone();

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || -> Result<(), String> {
                let mut host =
                    RustJobDeckHost::open(&server_dir, None, None, 10).expect("open host");
                let _ = ready_tx.send(());
                serve_single_named_pipe_request(&server_pipe, |req| host.handle_command(req, 11))?;
                serve_single_named_pipe_request(&server_pipe, |req| host.handle_command(req, 12))
            })
            .expect("spawn server");
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("rec pipe server ready");

        let mut shell = StudioShellState::default();
        let mut import_resp = Err("not connected".to_string());
        for _ in 0..100 {
            import_resp = shell.import_recording_env_over_pipe(
                &pipe,
                &manifest_path.to_string_lossy(),
                &tmp.to_string_lossy(),
            );
            if import_resp.is_ok() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        let imp_val: serde_json::Value =
            serde_json::from_str(&import_resp.expect("import resp")).expect("parse import");
        assert_eq!(imp_val["ok"], true, "{imp_val}");
        assert_eq!(imp_val["physical_dispatch_allowed"], false);

        let mut pub_resp = Err("not connected".to_string());
        for _ in 0..100 {
            pub_resp = shell.publish_recording_tick_over_pipe(&pipe, 1000, "telemetry_only");
            if pub_resp.is_ok() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        let pub_val: serde_json::Value =
            serde_json::from_str(&pub_resp.expect("pub resp")).expect("parse pub");
        assert_eq!(pub_val["ok"], true, "{pub_val}");
        assert_eq!(pub_val["may_dispatch"], false);
        assert_eq!(pub_val["replay_namespace"], "replay::studio-rec-01");

        handle.join().unwrap().expect("server ok");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn studio_build_spec_editor_ghost_ab_and_multi_window_arbiter_workbench_fail_closed() {
        use maelstrom_core::adapter_manifest::AdapterManifest;
        use maelstrom_core::recording_env::{
            ClockAlignment, FieldProvenance, LegalActionCandidate, MultiWindowEncounterArbiter,
            NeutralRecordedObservation, ObservationBinding, RecordedAssetKind, RecordedAssetRef,
            RecordedEncounterProvider, RecordedFrameRecord, RecordingManifest, ReplayModalityMask,
            ReplayNamespace, ReplayProviderMode, ViewportMetadata,
        };
        use maelstrom_core::universal_goal::{CapabilityStep, CapabilityVerb};
        use std::collections::BTreeMap;

        let games_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let mut shell = StudioShellState::default();
        let count = shell
            .load_build_specs_from_file(&games_dir.join("minecraft/build-specs.json"))
            .expect("load mc specs");
        assert!(count >= 1);
        let spec_id = shell.build_spec_view.loaded_specs[0].spec_id.clone();
        let phase_id = shell.build_spec_view.loaded_specs[0].phases[0]
            .phase_id
            .clone();
        let orig_steps = shell.build_spec_view.loaded_specs[0].phases[0].steps.len();

        let mc_manifest = AdapterManifest::from_json(
            &std::fs::read_to_string(games_dir.join("minecraft/manifest.json"))
                .expect("read mc manifest"),
        )
        .expect("parse mc manifest");

        // 1. Unknown capability fails closed and does NOT mutate loaded_specs.
        let bad_step = CapabilityStep {
            verb: CapabilityVerb::Manipulate,
            adapter_capability_id: "TotallyUnknownCapability".into(),
            target_label: None,
        };
        assert!(shell
            .add_validated_build_spec_step(&spec_id, &phase_id, bad_step, &mc_manifest)
            .is_err());
        assert_eq!(
            shell.build_spec_view.loaded_specs[0].phases[0].steps.len(),
            orig_steps
        );

        // 2. Declared manifest capability succeeds, and removal restores count while refusing last step.
        let good_step = CapabilityStep {
            verb: CapabilityVerb::Manipulate,
            adapter_capability_id: "Interact".into(),
            target_label: Some("lever".into()),
        };
        let new_len = shell
            .add_validated_build_spec_step(&spec_id, &phase_id, good_step, &mc_manifest)
            .expect("valid step added");
        assert_eq!(new_len, orig_steps + 1);
        let restored_len = shell
            .remove_build_spec_step(&spec_id, &phase_id, new_len - 1)
            .expect("remove added step");
        assert_eq!(restored_len, orig_steps);
        while shell.build_spec_view.loaded_specs[0].phases[0].steps.len() > 1 {
            let last = shell.build_spec_view.loaded_specs[0].phases[0].steps.len() - 1;
            shell
                .remove_build_spec_step(&spec_id, &phase_id, last)
                .expect("trim step");
        }
        assert!(shell
            .remove_build_spec_step(&spec_id, &phase_id, 0)
            .is_err());

        // 3. Episode timeline preview records Ghost A/B diff rows alongside divergence count.
        let base_entry = InputRollEntry {
            frame_index: 7,
            timestamp_ms: 112,
            input_summary: "W".into(),
            drive_mode: "Go".into(),
            active_card_id: "c1".into(),
            shadow_disagreement: false,
        };
        let mut cand_entry = base_entry.clone();
        cand_entry.input_summary = "Pass".into();
        let div = shell.load_episode_timeline_preview(
            vec![EpisodeTimelineItem {
                episode_id: "ep-1".into(),
                workspace_slug: "minecraft".into(),
                outcome: "Success".into(),
                ach_hypothesis: None,
                pinned_golden: true,
            }],
            &[base_entry],
            &[cand_entry],
        );
        assert_eq!(div, 1);
        assert_eq!(shell.episode_timeline.ghost_ab_diffs.len(), 1);
        assert!(shell.episode_timeline.ghost_ab_diffs[0].diverged);

        // 4. Multi-window arbiter preview fails closed when empty, succeeds on 2 windows.
        let mut arbiter = MultiWindowEncounterArbiter::new();
        assert!(shell
            .preview_multi_window_arbiter(&arbiter, 1000, ReplayProviderMode::PixelsOnly)
            .is_err());

        let digest: String = core::iter::repeat('d').take(64).collect();
        let make_prov = |session: &str, window: &str, enc: &str| {
            let ns = ReplayNamespace::new(session).expect("ns");
            let binding = ObservationBinding {
                target_session_id: session.into(),
                target_window_id: window.into(),
                encounter_id: enc.into(),
                actor_id: "wizard-self".into(),
                round: Some(1),
                revision: 1,
                card_instance_id: None,
            };
            let clock = ClockAlignment {
                source_clock_ms: 1000,
                virtual_time_ms: 1000,
                uncertainty_ms: 2,
                gap_ms: 0,
            };
            let obs = NeutralRecordedObservation {
                replay_namespace: ns,
                binding: binding.clone(),
                clock,
                modalities: ReplayModalityMask::default(),
                in_combat: Some(true),
                entities: Vec::new(),
                party_vitals: Vec::new(),
                ordered_interrupts: Vec::new(),
                mitigation_expiries: Vec::new(),
                legal_action_candidates: vec![LegalActionCandidate {
                    action_id: "strike:boss".into(),
                    label: "Strike".into(),
                    card_instance_id: None,
                    target_actor_id: Some("boss".into()),
                    legal: true,
                    provenance: FieldProvenance::observed("studio-test", 0, 1.0),
                }],
                ui_tree_nodes: Vec::new(),
                events: Vec::new(),
                field_provenance: BTreeMap::new(),
                raw_unknown_fields: BTreeMap::new(),
            };
            let mut hashes = BTreeMap::new();
            hashes.insert("png-0".into(), digest.clone());
            RecordedEncounterProvider::import(
                RecordingManifest {
                    schema_version: 1,
                    session_id: session.into(),
                    target_window_id: window.into(),
                    game_id: "wizard101".into(),
                    viewport: ViewportMetadata {
                        width: 1280,
                        height: 720,
                        dpi: 96,
                        build_id: "studio-test".into(),
                        schema_version: 1,
                    },
                    assets: vec![RecordedAssetRef {
                        asset_id: "png-0".into(),
                        relative_path: "frames/0.png".into(),
                        sha256: digest.clone(),
                        kind: RecordedAssetKind::VideoChunk,
                        byte_len: 128,
                    }],
                    frames: vec![RecordedFrameRecord {
                        frame_id: format!("{window}-f0"),
                        clock,
                        binding,
                        asset_ids: vec!["png-0".into()],
                        pixel_observation: Some(obs),
                        ui_tree_observation: None,
                        telemetry_observation: None,
                        raw_unknown_fields: BTreeMap::new(),
                        scorer_truth: None,
                    }],
                },
                &hashes,
            )
            .expect("import")
        };

        arbiter
            .register_window(make_prov("sess-1", "win-1", "enc-1"))
            .expect("reg 1");
        arbiter
            .register_window(make_prov("sess-2", "win-2", "enc-2"))
            .expect("reg 2");
        arbiter
            .set_turn_deadline("win-1", 1000, ReplayProviderMode::PixelsOnly, 1800)
            .expect("dl 1");
        arbiter
            .set_turn_deadline("win-2", 1000, ReplayProviderMode::PixelsOnly, 1400)
            .expect("dl 2");

        let preview = shell
            .preview_multi_window_arbiter(&arbiter, 1000, ReplayProviderMode::PixelsOnly)
            .expect("preview ok");
        assert_eq!(preview.windows.len(), 2);
        assert_eq!(preview.next_urgent_window_id.as_deref(), Some("win-2"));
        assert_eq!(preview.next_urgent_slack_ms, Some(400));
        assert_eq!(preview.total_dispatches, 0);
        assert!(shell.recording_workbench.last_preview.is_some());
    }

    #[test]
    fn test_diego_observer_ui() {
        let mut shell = StudioShellState::default();
        let tmp = std::env::temp_dir().join(format!(
            "maelstrom_studio_diego_observer_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let report_path = tmp.join("run1").join("report.json");
        let report_str = report_path.display().to_string();

        let pub_msg = shell
            .publish_diego_demo_report(&report_str)
            .expect("publish demo report");
        assert!(pub_msg.contains("published Diego demo report"), "{pub_msg}");
        assert!(report_path.is_file());

        let chk_msg = shell
            .check_diego_report_offline(&report_str)
            .expect("check demo report");
        assert!(chk_msg.contains("validated Diego report"), "{chk_msg}");

        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root");
        let pet_pack = repo_root.join("tools/fixtures/game_packs/pet-dance/pack.json");
        let pet_sess = repo_root.join("tools/fixtures/game_packs/session.json");
        let eval_msg = shell
            .evaluate_draft_game_pack_offline(
                &pet_pack.display().to_string(),
                &pet_sess.display().to_string(),
            )
            .expect("evaluate draft pack");
        assert!(eval_msg.contains("dispatches=0"), "{eval_msg}");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_shadow_ecs_inspector_and_span_scrubber_ui() {
        use maelstrom_core::engine_profiler::PrimingTier;
        use maelstrom_core::external_prior::{
            ExternalPrior, ExternalPriorStore, PriorKind, PriorProvenance, PriorSourceKind,
            TrustLevel,
        };
        use maelstrom_core::logical_contract::{
            AttachmentPlane, LogicalKey, LogicalValue, Observation,
        };
        use maelstrom_core::native_lexicon::{
            GameLexiconPack, MacroPhase, NativeLabel, ShadowEcsWorld, SpaceModel,
            SpaceTimeTopology, TimeModel,
        };

        let mut shell = StudioShellState::default();
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root");
        let w101_lex_path = repo_root.join("games/w101/lexicon.json");
        let msg = shell
            .load_shadow_ecs_lexicon_file(&w101_lex_path.display().to_string())
            .expect("load w101 lexicon");
        assert!(msg.contains("inspected w101"), "{msg}");
        assert_eq!(shell.shadow_ecs_inspector.spans.len(), 1);

        // Second span: ActiveExploration + NeedsRecheck + quarantined prior.
        let raw = std::fs::read_to_string(&w101_lex_path).expect("read");
        let pack = GameLexiconPack::from_json(&raw).expect("pack");
        let mut world = ShadowEcsWorld::from_pack(&pack).expect("world");
        world.macro_phase = MacroPhase::ActiveExploration;
        world.topology = SpaceTimeTopology {
            space: SpaceModel::FreeRoam3D,
            time: TimeModel::RealTime,
        };
        world
            .ingest_observation(&Observation {
                key: LogicalKey::new("vital.health_ratio").unwrap(),
                value: LogicalValue::Float(0.95),
                plane: AttachmentPlane::Surface,
                timestamp_ns: 1_000,
                source: "surface.gauge".into(),
                epoch_generation: 1,
            })
            .unwrap();
        world
            .ingest_observation(&Observation {
                key: LogicalKey::new("backend.vital.health_ratio").unwrap(),
                value: LogicalValue::Float(0.25),
                plane: AttachmentPlane::Process,
                timestamp_ns: 1_005,
                source: "marionette.ui_tree".into(),
                epoch_generation: 1,
            })
            .unwrap();
        world.reconcile_planes(1_010, 500_000);

        let mut priors = ExternalPriorStore::new();
        let sha = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";
        priors
            .insert(ExternalPrior {
                id: 1,
                trust: TrustLevel::ExternalPrior,
                provenance: PriorProvenance {
                    source_id: 11,
                    source_uri: "https://wiki.example/1".into(),
                    source_kind: PriorSourceKind::WikiCatalog,
                    app_version_sha256: sha.into(),
                    confirmations: 0,
                    contradictions: 0,
                    ingested_at_ms: 10,
                },
                kind: PriorKind::StaticFact {
                    target_archetype: "w101:high_loremagus".into(),
                    component: Some(NativeLabel::parse("reality.tier.boss").unwrap()),
                    property_key: None,
                    property_value: None,
                },
            })
            .unwrap();
        priors
            .record_evidence(1, false, AttachmentPlane::Process, sha)
            .unwrap();

        shell.inspect_shadow_ecs_offline(
            "games/w101/lexicon.json",
            &world,
            &priors,
            PrimingTier::Tier1FullPrimed,
        );
        assert_eq!(shell.shadow_ecs_inspector.recheck_nodes, 1);
        assert!(shell
            .shadow_ecs_inspector
            .prior_trust_summary
            .contains("quarantined=1"));
        assert_eq!(shell.shadow_ecs_inspector.spans.len(), 2);
        assert_eq!(shell.scrub_action_span(0).unwrap().span_id, 1);
        assert_eq!(shell.scrub_action_span(1).unwrap().span_id, 2);

        // Headless egui render check (zero panics).
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                shell.render_shadow_ecs_inspector_panel(ui);
            });
        });
    }

    #[test]
    fn test_build_spec_dag_and_deck_card_interactive_editor_fail_closed_and_roundtrip() {
        let mut shell = StudioShellState::default();
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root");
        let games_dir = repo_root.join("games");

        // 1. Load Minecraft BuildSpecs and compute Phase + Recovery DAG.
        shell
            .load_build_specs_from_file(&games_dir.join("minecraft/build-specs.json"))
            .expect("load mc build-specs");
        let dag_len = shell.refresh_selected_build_spec_dag();
        assert!(
            dag_len >= 3,
            "expected nominal + acceptance + recovery DAG edges"
        );
        assert!(shell
            .deck_authoring
            .active_dag_edges
            .iter()
            .any(|e| e.is_recovery_arc));

        // 2. Load Minecraft decks.json into the interactive editor.
        let deck_count = shell
            .load_workspace_decks_offline(&games_dir, "minecraft")
            .expect("load mc decks");
        assert_eq!(deck_count, 3);

        let manifest_raw =
            std::fs::read_to_string(games_dir.join("minecraft/manifest.json")).expect("manifest");
        let manifest: maelstrom_core::adapter_manifest::AdapterManifest =
            serde_json::from_str(&manifest_raw).expect("parse manifest");

        // Negative A: unbound LeafActionId rejected without mutating loaded_decks.
        assert!(shell
            .upsert_validated_deck_entry(
                "deck.approach",
                PackDeckEntrySpec {
                    entry_id: "mc.bad".into(),
                    label: "Bad".into(),
                    sub_deck_id: None,
                    leaf_action_id: Some("TeleportFlyHack".into()),
                    cost_units: 1,
                },
                &manifest,
            )
            .is_err());

        // Negative B: keep_out action ("overwrite_save") rejected fail-closed.
        assert!(shell
            .upsert_validated_deck_entry(
                "deck.approach",
                PackDeckEntrySpec {
                    entry_id: "mc.keepout".into(),
                    label: "KeepOut".into(),
                    sub_deck_id: None,
                    leaf_action_id: Some("overwrite_save".into()),
                    cost_units: 1,
                },
                &manifest,
            )
            .is_err());

        // Negative C: direct self-cycle SubDeckId rejected fail-closed.
        assert!(shell
            .upsert_validated_deck_entry(
                "deck.approach",
                PackDeckEntrySpec {
                    entry_id: "mc.cycle".into(),
                    label: "Self Cycle".into(),
                    sub_deck_id: Some("deck.approach".into()),
                    leaf_action_id: None,
                    cost_units: 0,
                },
                &manifest,
            )
            .is_err());

        // Positive: bound `Interact` step accepted and round-trips to a temp workspace directory cleanly.
        let updated_len = shell
            .upsert_validated_deck_entry(
                "deck.approach",
                PackDeckEntrySpec {
                    entry_id: "mc.check_lever".into(),
                    label: "Interact Lever".into(),
                    sub_deck_id: None,
                    leaf_action_id: Some("Interact".into()),
                    cost_units: 1,
                },
                &manifest,
            )
            .expect("valid upsert");
        assert_eq!(updated_len, 2);

        let tmp = std::env::temp_dir().join(format!("studio-deck-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("minecraft")).expect("mkdir tmp");
        std::fs::write(tmp.join("minecraft/manifest.json"), &manifest_raw).expect("copy manifest");
        let saved_msg = shell
            .validate_and_save_decks_to_workspace(&tmp, "minecraft")
            .expect("save decks");
        assert!(saved_msg.contains("Saved 3 validated deck(s)"));

        // Reload from saved file to verify clean round-trip.
        let mut reloaded = StudioShellState::default();
        assert_eq!(
            reloaded
                .load_workspace_decks_offline(&tmp, "minecraft")
                .expect("reload"),
            3
        );
        assert_eq!(reloaded.deck_authoring.loaded_decks[0].entries.len(), 2);
        let _ = std::fs::remove_dir_all(&tmp);

        // Headless egui render check (zero panics).
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                shell.render_build_spec_dag_and_deck_editor_panel(ui);
            });
        });
    }

    #[test]
    fn progressive_ux_rings_plain_english_faults_and_steward_drawer_drop_stale_attempts() {
        let mut shell = StudioShellState::default();
        assert_eq!(shell.ux_ring, UserExperienceRing::Player);
        assert_eq!(visible_panes_for_ux_ring(shell.ux_ring).len(), 2);
        shell.ux_ring = UserExperienceRing::Tinkerer;
        assert_eq!(visible_panes_for_ux_ring(shell.ux_ring).len(), 4);
        shell.ux_ring = UserExperienceRing::Tuner;
        assert_eq!(visible_panes_for_ux_ring(shell.ux_ring).len(), 6);
        shell.ux_ring = UserExperienceRing::Architect;
        assert_eq!(visible_panes_for_ux_ring(shell.ux_ring).len(), 10);

        let plain = translate_fault_plain_english("KEEP_OUT_VETO");
        assert!(plain.contains("protected menu"));

        // Open Ctrl+K Steward drawer and advance attempt sequence twice (`seq = 2`).
        let seq1 = shell.begin_steward_attempt("Why did navigation pause?");
        assert_eq!(seq1, 1);
        assert!(shell.steward_drawer.is_open);
        let seq2 = shell.begin_steward_attempt("Suggest calmer turn gain");
        assert_eq!(seq2, 2);

        // Out-of-order stale reply from `seq = 1` must be dropped!
        let stale = maelstrom_platform::steward_provider::StewardProposal::new_candidate(
            1,
            "local-ollama",
            maelstrom_platform::steward_provider::StewardLocality::SameHost,
            maelstrom_platform::steward_provider::StewardTaskKind::ExplainFault,
            "Stale answer",
            None,
        );
        assert!(!shell.ingest_steward_proposal_if_fresh(stale));
        assert!(shell.steward_drawer.pending_proposal.is_none());

        // Matching reply (`seq = 2`) is accepted as Candidate-only and can be discarded cleanly.
        let fresh = maelstrom_platform::steward_provider::StewardProposal::new_candidate(
            2,
            "lan-rig",
            maelstrom_platform::steward_provider::StewardLocality::RemoteHost,
            maelstrom_platform::steward_provider::StewardTaskKind::TuneThresholds,
            "Lower mouse_deg_per_count by 8%",
            Some(r#"{"mouse_deg_per_count":0.138}"#.into()),
        );
        assert!(shell.ingest_steward_proposal_if_fresh(fresh));
        assert_eq!(
            shell
                .steward_drawer
                .pending_proposal
                .as_ref()
                .unwrap()
                .proposal_status,
            "Candidate"
        );
        shell.discard_steward_proposal();
        assert!(shell.steward_drawer.pending_proposal.is_none());
    }

    #[test]
    fn clip_and_talk_vibe_composer_ambiguity_pin_mid_run_refinement_and_reverse_vibe_sync_work() {
        let mut shell = StudioShellState::default();
        shell.active_workspace = Some("skyrim".into());
        shell.open_clip_and_talk_composer(
            Some((900, 1_800)),
            Some(maelstrom_core::executive_state::ObservationPin {
                tick_id: 14_209,
                spatial_roi_norm: Some((0.2, 0.3, 0.1, 0.1)),
                set_of_mark_anchor: Some("[A7]".into()),
                operator_note: "bridge jump turn-in".into(),
            }),
        );
        let known = vec![
            String::from("sys.health_pct"),
            String::from("item.iron_armor"),
            String::from("item.urn_small"),
        ];
        let r1 = shell.compile_vibe_prompt_in_drawer(
            "Keep health above half, grab alchemy herbs, don't touch mystical crystal",
            &known,
            2,
            2,
            &[],
        );
        assert!(r1.stance_line.contains("TON(180ms)"));
        assert_eq!(shell.steward_drawer.pending_ambiguity_pins.len(), 2);

        // Bind ungrounded inhibit pin -> receipt updates immediately.
        let inhibit_pin_id = shell
            .steward_drawer
            .pending_ambiguity_pins
            .iter()
            .find(|p| p.unresolved_symbol == "mystical crystal")
            .unwrap()
            .pin_id;
        let r2 = shell
            .resolve_drawer_ambiguity_pin(inhibit_pin_id, "item.soul_gem_trap")
            .unwrap();
        assert!(r2.inhibit_line.contains("item.soul_gem_trap"));

        // Mid-run refinement bumps speed & adds urn_small inhibit.
        let r3 = shell
            .refine_active_job_card_mid_run(
                "Too timid, push faster and stop checking urn small",
                &known,
            )
            .unwrap();
        assert!(r3.stance_line.contains("Speed 82%"));
        assert!(r3.inhibit_line.contains("item.urn_small"));

        // Reverse Vibe-Coding: operator manually drags TON timer from 180ms -> 320ms in View B PLC editor;
        // plain-English GambitReceipt updates automatically!
        let mut edited = shell.steward_drawer.active_job_card.clone().unwrap();
        for coil in &mut edited.stages[0].attached_draft_rungs[1].coils {
            if let maelstrom_core::ladder_logic::LadderCoil::Ton {
                ref mut preset_ms, ..
            } = *coil
            {
                *preset_ms = 320.0;
            }
        }
        let r4 = shell.sync_reverse_vibe_receipt_from_card_edit(edited);
        assert!(r4.stance_line.contains("TON(320ms)"));

        // Guided-NPC -> ProtagonistMce leash switch + GM Side-Quest toast acceptance.
        shell.apply_studio_director_cue(
            maelstrom_core::gamer_cognition::DirectorCue::SetAutonomyLeash(
                maelstrom_core::gamer_cognition::AutonomyTier::ProtagonistMce,
            ),
        );
        assert_eq!(
            shell.steward_drawer.autonomy_leash,
            maelstrom_core::gamer_cognition::AutonomyTier::ProtagonistMce
        );
        shell.steward_drawer.pitched_side_quests.push(
            maelstrom_core::executive_state::EpistemicSideQuest {
                quest_id: 91,
                archetype: maelstrom_core::executive_state::QuestArchetype::FrontierCartography,
                gm_pitch: "Map waterfall alcove".into(),
                expected_info_gain_q16: 30_000,
                estimated_hazard_q16: 3_000,
                max_detour_ticks: 900,
                max_tether_radius_norm: 12_000,
                resume_policy:
                    maelstrom_core::executive_state::DetourResumePolicy::ReturnToBreadcrumb,
            },
        );
        assert!(shell.respond_to_side_quest_toast(91, true).is_some());
        assert!(shell.steward_drawer.pitched_side_quests.is_empty());
    }
}
