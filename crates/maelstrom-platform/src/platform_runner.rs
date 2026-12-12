//! `platform_runner`: End-to-end platform execution runner integrating OS window tracking,
//! screen capture, zero-copy visual reflex analysis, executive game autonomy, and fail-safe actuation.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Closed-Loop Execution: Captures live client frames, analyzes visual state via `VisualReflexEngine`,
//!    evaluates decision logic via `AutonomousGameEngine`, and dispatches safe actuation.
//! 2. Supervisory Safety Gating: Automatically pauses execution and emergency-releases held inputs
//!    upon window focus loss, loading screen detection, visual motion, or capture errors.
//! 3. Zero Dangling State: All physical keyboard and mouse latches are tracked and guaranteed
//!    released on pauses, mode transitions, or runner detachment.
//! 4. Pluggable Backends: Works natively with Win32 APIs or in offline deterministic test harnesses.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.host.runtime-runner",
        inputs: &["window", "frames", "supervisor"],
        outputs: &["input-events", "cycle-report"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Resources,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use maelstrom_core::costmap::Vec2D;
use maelstrom_core::costmap_kinematics::KinematicLimits;
use maelstrom_core::dispatch_supervisor::{DispatchState, OperatingMode};
use maelstrom_core::maelstrom_vm::{
    BackendInteractionPolicy, ChannelVoteResult, ClientMemorySample, DirectionField,
    DirectionInfluence, DirectionResolution, DualChannelVoter, EpisodeRecord, EpisodeRecorder,
    EpisodeScore, EpisodeScorer, FlightRecorderBuffer, FlightRecorderFrame, InnovationGateVerdict,
    InteractionChannel, InteractionDecision, InteractionLayer, KinematicInnovationGate,
    MemoryValidationReport, MotionTrainingSample, MovementProfileRegistry, RecoveryMonitor,
    RecoveryPhase, RoutePlan, ShadowComparisonReport, ShadowObserver, TriggerBus, TriggeredOutput,
    UiTreeTelemetrySnapshot, WrapperCyclePhase,
};
use maelstrom_core::normalized_interaction::{InteractionViewport, NormalizedInteractionScaler};
use maelstrom_core::spline_path::{plan_speed_profile, SpeedProfileSample};
use maelstrom_core::steering::{Pose2D, PurePursuitController};
use maelstrom_core::viewport_grid::{GridPane3x3, NormalizedRect};
use maelstrom_core::InputEvent;

use maelstrom_reflex::capture_service::{
    AppropriatedCaptureBundle, CaptureAppropriationRequest, CaptureService, CaptureViewSelection,
    PaneFidelity,
};
use maelstrom_reflex::combat_hand_vision::{inspect_combat_hand_slots, HandSlotObservation};
use maelstrom_reflex::pane_subscription::{PaneSlice, PixelFormat};
use maelstrom_reflex::visual_reflex::VisualReflexEngine;

use maelstrom_w101::w101_game_pack::W101GamePack;

use maelstrom_w101::autonomous_game_engine::{
    AutonomousEngineConfig, AutonomousGameEngine, CombatDecision, CombatSessionPhase,
    DeckProfileTag, DialogueState, EngineCycleOutput, EngineState, VisualReflexInput,
};
use maelstrom_w101::bazaar_and_crafting_orchestrator::{
    BazaarAndCraftingPhase, CraftingRecipe, CraftingStationKind,
};
use maelstrom_w101::castle_housing_and_plot_engine::{HousingSessionPhase, SeedSpecification};
use maelstrom_w101::castle_magic_and_estate_orchestrator::CastleMagicPhase;
use maelstrom_w101::combat_farming_loop::{CombatFarmingLoop, FarmingTargetMode};
use maelstrom_w101::combat_session_orchestrator::{
    CombatOrchestratorConfig, CombatSessionOrchestrator,
};
use maelstrom_w101::combat_turn_evaluator::{
    CombatCardCandidate, CombatPips, CombatTurnEvaluator, CombatantState, MagicSchool,
    SpellCardType,
};
use maelstrom_w101::fishing_domain::FishingSessionStats;
use maelstrom_w101::fishing_session_orchestrator::{
    FishingSessionOrchestrator, FishingSessionPhase,
};
use maelstrom_w101::gardening_session_orchestrator::GardeningSessionPhase;
use maelstrom_w101::minigame_domain::SilverChestPuzzleType;
use maelstrom_w101::navigation_session_orchestrator::MobHazard;
use maelstrom_w101::normalized_combat_layout::NormalizedCombatLayout;
use maelstrom_w101::pet_and_cantrip_arbiter::PetAndCantripArbiter;
use maelstrom_w101::pet_pavilion_orchestrator::{PetPavilionOrchestrator, PetTrainingPhase};
use maelstrom_w101::quest_interpreter::W101QuestFact;
use maelstrom_w101::quest_route_synthesizer::{QuestChain, QuestRoute};
use maelstrom_w101::silver_chest_orchestrator::{SilverChestOrchestrator, SilverChestPhase};
use maelstrom_w101::treasure_card_quiver::{SideboardQuiver, TcCategory};
use maelstrom_w101::vitals_recovery_manager::{VitalsRecoveryConfig, VitalsRecoveryManager};
use maelstrom_w101::w101_timer_monitor::{W101TimerAndRegenMonitor, W101TimerSnapshot};
use maelstrom_w101::RungEvaluationResult;

use crate::client_probe::{ClientProcessProbe, WindowsClientProcessProbe};
use crate::data_server::{BroadcastSnapshot, MaelstromDataServer};
use crate::deckbook_overlay::{DeckbookOverlayCoordinator, DeckbookOverlayEvent, PhysicalRect};
use crate::focus_supervisor::{FocusState, FocusSupervisor, WindowFocusController};
use crate::overlay_window::DeckbookOverlayManager;
use crate::safe_input_actuator::FailSafeInputActuator;
use crate::{InputActuator, PlatformError, ScreenCapturer, WindowTracker};

/// Mock window tracker for offline simulation and unit testing.
#[derive(Debug, Default)]
pub struct MockWindowTracker {
    pub windows: Mutex<HashMap<String, u64>>,
    pub bounds: Mutex<HashMap<u64, (i32, i32, u32, u32)>>,
    pub foreground_hwnd: Mutex<Option<u64>>,
}

impl MockWindowTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_window(&self, title: &str, hwnd: u64, bounds: (i32, i32, u32, u32)) {
        self.windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(title.to_string(), hwnd);
        self.bounds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(hwnd, bounds);
    }

    pub fn set_foreground(&self, hwnd: Option<u64>) {
        *self
            .foreground_hwnd
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = hwnd;
    }
}

impl WindowTracker for MockWindowTracker {
    fn find_window(&self, title_or_class: &str) -> Result<u64, PlatformError> {
        self.windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(title_or_class)
            .copied()
            .ok_or_else(|| PlatformError::WindowNotFound(title_or_class.to_string()))
    }

    fn get_client_bounds(&self, hwnd: u64) -> Result<(i32, i32, u32, u32), PlatformError> {
        self.bounds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&hwnd)
            .copied()
            .ok_or_else(|| PlatformError::Generic(format!("HWND 0x{:X} bounds not found", hwnd)))
    }

    fn is_in_foreground(&self, hwnd: u64) -> bool {
        self.foreground_hwnd
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map_or(true, |f| f == hwnd)
    }
}

impl WindowFocusController for MockWindowTracker {
    fn is_foreground(&self, hwnd: u64) -> bool {
        self.foreground_hwnd
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map_or(true, |f| f == hwnd)
    }

    fn snap_foreground(&self, hwnd: u64) -> Result<bool, PlatformError> {
        *self
            .foreground_hwnd
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(hwnd);
        Ok(true)
    }

    fn is_valid_window(&self, hwnd: u64) -> bool {
        self.bounds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&hwnd)
    }
}

/// Mock screen capturer for offline simulation and unit testing.
#[derive(Debug, Default)]
pub struct MockScreenCapturer {
    pub buffer: Mutex<Vec<u8>>,
    pub width: Mutex<u32>,
    pub height: Mutex<u32>,
    pub fail_capture: Mutex<bool>,
}

impl MockScreenCapturer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_frame(&self, width: u32, height: u32, buffer: Vec<u8>) {
        *self.width.lock().unwrap_or_else(|e| e.into_inner()) = width;
        *self.height.lock().unwrap_or_else(|e| e.into_inner()) = height;
        *self.buffer.lock().unwrap_or_else(|e| e.into_inner()) = buffer;
    }

    pub fn set_solid_color(&self, width: u32, height: u32, r: u8, g: u8, b: u8) {
        let mut buf = vec![0u8; (width * height * 4) as usize];
        for i in 0..(width * height) as usize {
            let offset = i * 4;
            buf[offset] = b; // Bgra8 format
            buf[offset + 1] = g;
            buf[offset + 2] = r;
            buf[offset + 3] = 255;
        }
        self.set_frame(width, height, buf);
    }

    /// Sets up a synthetic frame featuring an active NPC dialogue bubble across the BottomCenter pane.
    pub fn set_dialogue_frame(&self, width: u32, height: u32) {
        let mut buf = vec![0u8; (width * height * 4) as usize];
        // Background scenery
        for i in 0..(width * height) as usize {
            let offset = i * 4;
            buf[offset] = 120; // B
            buf[offset + 1] = 100; // G
            buf[offset + 2] = 80; // R
            buf[offset + 3] = 255;
        }

        // BottomCenter pane (x in width/3..2*width/3, y in 2*height/3..height)
        let bottom_y_start = (height * 2) / 3;
        let bc_x_start = width / 3;
        let bc_x_end = (width * 2) / 3;
        let bc_w = bc_x_end - bc_x_start;
        let bc_h = height - bottom_y_start;

        // Dialogue parchment body: u in [0.15, 0.85], v in [0.20, 0.80] of BottomCenter
        let dlg_x_start = bc_x_start + (bc_w * 15) / 100;
        let dlg_x_end = bc_x_start + (bc_w * 85) / 100;
        let dlg_y_start = bottom_y_start + (bc_h * 20) / 100;
        let dlg_y_end = bottom_y_start + (bc_h * 80) / 100;

        for y in dlg_y_start..dlg_y_end {
            for x in dlg_x_start..dlg_x_end {
                let offset = ((y * width + x) * 4) as usize;
                buf[offset] = 120; // B
                buf[offset + 1] = 175; // G
                buf[offset + 2] = 210; // R (dialogue parchment)
                buf[offset + 3] = 255;
            }
        }

        // Text ink strokes
        let line_height = (dlg_y_end - dlg_y_start) / 5;
        for line_idx in 1..4 {
            let text_y = dlg_y_start + line_idx * line_height;
            for y in text_y..(text_y + 3).min(dlg_y_end) {
                for x in (dlg_x_start + (bc_w * 10) / 100)..(dlg_x_end - (bc_w * 10) / 100) {
                    let offset = ((y * width + x) * 4) as usize;
                    buf[offset] = 30;
                    buf[offset + 1] = 30;
                    buf[offset + 2] = 30; // Dark text ink
                }
            }
        }

        // Advance prompt cue in lower right of dialogue window
        let adv_x_start = dlg_x_start + (bc_w * 55) / 100;
        let adv_x_end = dlg_x_end - (bc_w * 5) / 100;
        let adv_y_start = dlg_y_start + (bc_h * 45) / 100;
        let adv_y_end = dlg_y_end - (bc_h * 5) / 100;
        for y in adv_y_start..adv_y_end {
            for x in adv_x_start..adv_x_end {
                let offset = ((y * width + x) * 4) as usize;
                buf[offset] = 50; // B
                buf[offset + 1] = 180; // G
                buf[offset + 2] = 220; // R (gold cue)
            }
        }

        self.set_frame(width, height, buf);
    }

    /// Sets up a synthetic frame featuring an interaction prompt ("Press X to Talk") in the Center pane.
    pub fn set_interact_prompt_frame(&self, width: u32, height: u32) {
        let mut buf = vec![0u8; (width * height * 4) as usize];
        // Scenery background
        for i in 0..(width * height) as usize {
            let offset = i * 4;
            buf[offset] = 120; // B
            buf[offset + 1] = 100; // G
            buf[offset + 2] = 80; // R
            buf[offset + 3] = 255;
        }

        // Center pane: x in width/3..2*width/3, y in height/3..2*height/3
        let c_y_start = height / 3;
        let c_y_end = (height * 2) / 3;
        let c_x_start = width / 3;
        let c_x_end = (width * 2) / 3;
        let c_w = c_x_end - c_x_start;
        let c_h = c_y_end - c_y_start;

        // Prompt banner in lower portion of Center pane: u in [0.30, 0.70], v in [0.65, 0.90]
        let prompt_x_start = c_x_start + (c_w * 30) / 100;
        let prompt_x_end = c_x_start + (c_w * 70) / 100;
        let prompt_y_start = c_y_start + (c_h * 65) / 100;
        let prompt_y_end = c_y_start + (c_h * 90) / 100;

        for y in prompt_y_start..prompt_y_end {
            for x in prompt_x_start..prompt_x_end {
                let offset = ((y * width + x) * 4) as usize;
                buf[offset] = 100; // B
                buf[offset + 1] = 160; // G
                buf[offset + 2] = 200; // R (parchment ribbon)
                buf[offset + 3] = 255;
            }
        }

        // Golden 'X' badge on left side of banner: u in [0.35, 0.50]
        let badge_x_start = prompt_x_start + (c_w * 5) / 100;
        let badge_x_end = prompt_x_start + (c_w * 20) / 100;
        let badge_y_start = prompt_y_start + (c_h * 3) / 100;
        let badge_y_end = prompt_y_end - (c_h * 3) / 100;

        for y in badge_y_start..badge_y_end {
            for x in badge_x_start..badge_x_end {
                let offset = ((y * width + x) * 4) as usize;
                buf[offset] = 40; // B
                buf[offset + 1] = 180; // G
                buf[offset + 2] = 230; // R (vibrant gold badge)
            }
        }

        // Dark 'X' stroke in center of badge
        let badge_mid_y = (badge_y_start + badge_y_end) / 2;
        let badge_mid_x = (badge_x_start + badge_x_end) / 2;
        for y in (badge_mid_y.saturating_sub(3))..(badge_mid_y + 3).min(badge_y_end) {
            for x in (badge_mid_x.saturating_sub(3))..(badge_mid_x + 3).min(badge_x_end) {
                let offset = ((y * width + x) * 4) as usize;
                buf[offset] = 20;
                buf[offset + 1] = 20;
                buf[offset + 2] = 20;
            }
        }

        self.set_frame(width, height, buf);
    }

    pub fn set_fail_capture(&self, fail: bool) {
        *self.fail_capture.lock().unwrap_or_else(|e| e.into_inner()) = fail;
    }

    /// Sets up a synthetic frame configuring combat deck presence, loading screen, and vitals.
    pub fn set_scene_frame(
        &self,
        width: u32,
        height: u32,
        in_combat: bool,
        is_loading: bool,
        health_ratio: f32,
        mana_ratio: f32,
    ) {
        if is_loading {
            self.set_solid_color(width, height, 0, 0, 0);
            return;
        }

        let mut buf = vec![0u8; (width * height * 4) as usize];
        for i in 0..(width * height) as usize {
            let offset = i * 4;
            buf[offset] = 120; // B
            buf[offset + 1] = 100; // G
            buf[offset + 2] = 80; // R
            buf[offset + 3] = 255;
        }

        let bottom_y_start = (height * 2) / 3;

        // BottomLeft: Health Globe (red fluid)
        let bl_x_end = width / 3;
        let bl_h = height - bottom_y_start;
        let fluid_h = (bl_h as f32 * health_ratio.clamp(0.0, 1.0)) as u32;
        let fluid_y_start = height.saturating_sub(fluid_h);
        for y in fluid_y_start..height {
            for x in 0..bl_x_end {
                let offset = ((y * width + x) * 4) as usize;
                buf[offset] = 30; // B
                buf[offset + 1] = 30; // G
                buf[offset + 2] = 220; // R (dominant red)
            }
        }

        // BottomRight: Mana Globe (blue fluid)
        let br_x_start = (width * 2) / 3;
        let br_h = height - bottom_y_start;
        let mana_fluid_h = (br_h as f32 * mana_ratio.clamp(0.0, 1.0)) as u32;
        let mana_fluid_y_start = height.saturating_sub(mana_fluid_h);
        for y in mana_fluid_y_start..height {
            for x in br_x_start..width {
                let offset = ((y * width + x) * 4) as usize;
                buf[offset] = 220; // B (dominant blue)
                buf[offset + 1] = 30; // G
                buf[offset + 2] = 30; // R
            }
        }

        // BottomCenter: Combat Deck (parchment)
        let bc_x_start = width / 3;
        let bc_x_end = (width * 2) / 3;
        if in_combat {
            for y in bottom_y_start..height {
                for x in bc_x_start..bc_x_end {
                    let offset = ((y * width + x) * 4) as usize;
                    buf[offset] = 80; // B
                    buf[offset + 1] = 160; // G
                    buf[offset + 2] = 210; // R (parchment)
                }
            }
        }

        self.set_frame(width, height, buf);
    }
}

impl ScreenCapturer for MockScreenCapturer {
    fn capture_client_area(&self, _hwnd: u64) -> Result<Vec<u8>, PlatformError> {
        if *self.fail_capture.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(PlatformError::CaptureFailed(
                "Injected mock capture failure".into(),
            ));
        }
        Ok(self
            .buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }
}

/// Configuration options for the platform runner.
#[derive(Debug, Clone, PartialEq)]
pub struct PlatformRunnerConfig {
    /// Window title to discover and track (e.g. "WizardGraphicalClient").
    pub target_title: String,
    /// Automatically attempt window attachment on tick if not attached.
    pub auto_attach: bool,
    /// Fallback resolution used before first window discovery.
    pub fallback_dimensions: (u32, u32),
}

impl Default for PlatformRunnerConfig {
    fn default() -> Self {
        Self {
            target_title: "WizardGraphicalClient".to_string(),
            auto_attach: true,
            fallback_dimensions: (1280, 720),
        }
    }
}

/// Report produced on each platform execution cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct PlatformCycleReport {
    pub cycle_number: u64,
    pub timestamp_ms: f64,
    pub hwnd: Option<u64>,
    pub client_bounds: (i32, i32, u32, u32),
    pub is_focused: bool,
    pub focus_state: Option<FocusState>,
    /// True only when this cycle captured a non-empty, size-valid client frame.
    pub capture_ok: bool,
    /// Effective verification state passed to `FocusSupervisor` and `AutonomousGameEngine`
    /// (`caller_verified && capture_ok && truth_constraints_clear`; always `false` when unattached).
    pub verified: bool,
    pub visual: VisualReflexInput,
    pub engine_state: EngineState,
    pub supervisor_state: DispatchState,
    pub dispatched_events_count: usize,
    pub held_keys_count: usize,
    pub held_buttons_count: usize,
    pub is_clean: bool,
    pub combat_round: u32,
    pub combat_phase: Option<CombatSessionPhase>,
    pub combat_decision: Option<CombatDecision>,
    pub combat_action_submitted: bool,
    pub dialogue_state: Option<DialogueState>,
    pub active_quest: Option<W101QuestFact>,
    pub current_zone: String,
    pub active_route: Option<QuestRoute>,
    pub objective_progress: Option<(u32, u32)>,
    pub objective_satisfied: bool,
    pub current_waypoint_index: usize,
    pub is_arrived: bool,
    pub available_potions: u32,
    pub is_vitals_recovering: bool,
    pub active_mark_zone: Option<String>,
    pub active_deck_profile: DeckProfileTag,
    pub sideboard_tc_count: usize,
    pub tc_demand: Option<TcCategory>,
    pub pet_will_cast_active: bool,
    pub cantrip_energy: (u32, u32),
    pub fishing_phase: Option<FishingSessionPhase>,
    pub fishing_stats: FishingSessionStats,
    pub pet_training_phase: Option<PetTrainingPhase>,
    pub pet_pavilion_runs_completed: u32,
    pub silver_chest_phase: Option<SilverChestPhase>,
    pub silver_chests_opened: u32,
    pub total_reagents_harvested: u32,
    pub total_wooden_chests_opened: u32,
    pub total_crown_purchases_blocked: u32,
    pub crown_purchase_blocked: bool,
    pub bazaar_crafting_phase: Option<BazaarAndCraftingPhase>,
    pub total_items_crafted: u32,
    pub gardening_phase: Option<GardeningSessionPhase>,
    pub total_mature_harvests: u32,
    pub total_elder_harvests: u32,
    pub housing_phase: Option<HousingSessionPhase>,
    pub total_plots_tilled: u32,
    pub total_seeds_planted: u32,
    pub castle_magic_phase: Option<CastleMagicPhase>,
    pub total_triggers_actuated: u32,
    pub total_tapestry_teleports: u32,
    pub subsystems: Vec<maelstrom_w101::domain_subsystem::SubsystemTelemetry>,
    pub overlay_dock_visible: bool,
    pub overlay_book_expanded: bool,
    pub overlay_surface_rendered: bool,
}

/// End-to-end platform execution runner coupling window tracking, capture service appropriation,
/// always-active recovery guard, backend memory/broadcast server, autonomous game decision logic,
/// and fail-safe input actuation.
pub struct PlatformRuntimeRunner {
    config: PlatformRunnerConfig,
    window_tracker: Arc<dyn WindowTracker>,
    focus_controller: Option<Arc<dyn WindowFocusController>>,
    focus_supervisor: Option<FocusSupervisor>,
    overlay_manager: Option<DeckbookOverlayManager>,
    screen_capturer: Arc<dyn ScreenCapturer>,
    actuator: Arc<FailSafeInputActuator>,
    client_probe: Arc<dyn ClientProcessProbe>,
    reflex_engine: VisualReflexEngine,
    engine: AutonomousGameEngine,
    recovery_monitor: RecoveryMonitor,
    capture_service: CaptureService,
    capture_request: CaptureAppropriationRequest,
    last_appropriated: Option<AppropriatedCaptureBundle>,
    data_server: MaelstromDataServer,
    active_route_plan: Option<RoutePlan>,
    active_speed_profile: Vec<SpeedProfileSample>,
    route_hop_cursor: usize,
    route_hop_started_ms: f64,
    /// First innovation-gated pose observed in the active route hop's origin zone (E-005f).
    route_hop_start_pose: Option<Pose2D>,
    /// Most recent innovation-gated pose observed in the active route hop's origin zone (E-005f).
    route_hop_last_pose: Option<Pose2D>,
    /// Route hop arrivals where pose was unmeasured, so no synthetic training sample was recorded.
    unmeasured_route_hop_arrivals: u64,
    profile_registry: MovementProfileRegistry,
    active_episode: Option<EpisodeRecorder>,
    completed_episodes: Vec<EpisodeRecord>,
    previous_resolved_heading: Option<f64>,
    last_direction: Option<DirectionResolution>,
    last_adaptive_steering: Option<maelstrom_core::steering::SteeringCommand>,
    flight_recorder: FlightRecorderBuffer,
    innovation_gate: KinematicInnovationGate,
    shadow_observer: ShadowObserver,
    shadow_mode_enabled: bool,
    last_sensor_vote: Option<ChannelVoteResult>,
    last_innovation_verdict: Option<InnovationGateVerdict>,
    incident_dumps: Vec<(String, Vec<FlightRecorderFrame>)>,
    /// Whether the previous engine cycle withheld an engagement for unread vitals.
    engagement_was_held: bool,
    continuous_data_supply: bool,
    memory_probe_interval_ticks: u64,
    last_ui_tree: Option<UiTreeTelemetrySnapshot>,
    trigger_bus: TriggerBus,
    w101_timers: W101TimerAndRegenMonitor,
    last_visual_reflex: Option<VisualReflexInput>,
    reflex_skips: u64,
    interaction_policy: BackendInteractionPolicy,
    attached_hwnd: Option<u64>,
    client_bounds: (i32, i32, u32, u32),
    cycle_counter: u64,
}

impl Drop for PlatformRuntimeRunner {
    fn drop(&mut self) {
        // Guarantee no panic-stop / uncleaned drop while attached or non-idle
        if let Some(hwnd) = self.attached_hwnd {
            let _ = self.actuator.release_all_held(hwnd);
        }
        let mut cleanup_events = Vec::new();
        let mut dummy_latches = maelstrom_core::maelstrom_vm::InputLatchTracker::new();
        self.recovery_monitor.request_safe_stop(
            "runner-dropped-while-active",
            &mut dummy_latches,
            &mut cleanup_events,
        );
    }
}

impl PlatformRuntimeRunner {
    /// Constructs a new `PlatformRuntimeRunner` with always-active `RecoveryMonitor`,
    /// `CaptureService` (`Real` + `Reduced` + `GridPane3x3`), `MaelstromDataServer`, and W101 `MapRouter`.
    pub fn new(
        config: PlatformRunnerConfig,
        window_tracker: Arc<dyn WindowTracker>,
        screen_capturer: Arc<dyn ScreenCapturer>,
        actuator: Arc<FailSafeInputActuator>,
        engine_config: AutonomousEngineConfig,
        evaluator: CombatTurnEvaluator,
        scaler: NormalizedInteractionScaler,
        mode: OperatingMode,
        seed: u64,
    ) -> Self {
        let engine = AutonomousGameEngine::new(engine_config, evaluator, scaler, mode, seed);
        let fallback_bounds = (
            0,
            0,
            config.fallback_dimensions.0,
            config.fallback_dimensions.1,
        );
        let mut data_server = MaelstromDataServer::new_w101_default("");
        data_server.router = W101GamePack::default_map_router();

        Self {
            config,
            window_tracker,
            focus_controller: None,
            focus_supervisor: None,
            overlay_manager: None,
            screen_capturer,
            actuator,
            client_probe: Arc::new(WindowsClientProcessProbe),
            reflex_engine: VisualReflexEngine::default(),
            engine,
            recovery_monitor: RecoveryMonitor::default(),
            capture_service: CaptureService::new(
                fallback_bounds.2.max(1),
                fallback_bounds.3.max(1),
                PixelFormat::Bgra8,
            ),
            capture_request: CaptureAppropriationRequest::for_panes(
                "maelstrom.runner",
                CaptureViewSelection::PanesOnly,
                vec![
                    GridPane3x3::TopRight,
                    GridPane3x3::Center,
                    GridPane3x3::BottomLeft,
                    GridPane3x3::BottomCenter,
                    GridPane3x3::BottomRight,
                ],
                PaneFidelity::Real,
            ),
            last_appropriated: None,
            data_server,
            active_route_plan: None,
            active_speed_profile: Vec::new(),
            route_hop_cursor: 0,
            route_hop_started_ms: 0.0,
            route_hop_start_pose: None,
            route_hop_last_pose: None,
            unmeasured_route_hop_arrivals: 0,
            profile_registry: MovementProfileRegistry::default(),
            active_episode: None,
            completed_episodes: Vec::new(),
            previous_resolved_heading: None,
            last_direction: None,
            last_adaptive_steering: None,
            flight_recorder: FlightRecorderBuffer::default(),
            innovation_gate: KinematicInnovationGate::default(),
            shadow_observer: ShadowObserver::default(),
            shadow_mode_enabled: false,
            last_sensor_vote: None,
            last_innovation_verdict: None,
            incident_dumps: Vec::new(),
            engagement_was_held: false,
            continuous_data_supply: true,
            memory_probe_interval_ticks: 10,
            last_ui_tree: None,
            trigger_bus: TriggerBus::new(),
            w101_timers: W101TimerAndRegenMonitor::default(),
            last_visual_reflex: None,
            reflex_skips: 0,
            interaction_policy: BackendInteractionPolicy::w101_exception_default(),
            attached_hwnd: None,
            client_bounds: fallback_bounds,
            cycle_counter: 0,
        }
    }

    pub fn with_client_probe(mut self, probe: Arc<dyn ClientProcessProbe>) -> Self {
        self.client_probe = probe;
        self
    }

    /// Attaches an active `FocusSupervisor` to enforce focus lock, inverted safety retreat,
    /// and graceful user takeover during runner execution cycles.
    pub fn with_focus_supervisor(
        mut self,
        supervisor: FocusSupervisor,
        controller: Arc<dyn WindowFocusController>,
    ) -> Self {
        self.focus_supervisor = Some(supervisor);
        self.focus_controller = Some(controller);
        self
    }

    pub fn focus_supervisor(&self) -> Option<&FocusSupervisor> {
        self.focus_supervisor.as_ref()
    }

    pub fn focus_supervisor_mut(&mut self) -> Option<&mut FocusSupervisor> {
        self.focus_supervisor.as_mut()
    }

    /// Attaches an interactive secondary Deckbook overlay coordinator (using default mock window backend).
    pub fn with_deckbook_overlay(mut self, overlay: DeckbookOverlayCoordinator) -> Self {
        self.overlay_manager = Some(DeckbookOverlayManager::with_mock(overlay));
        self
    }

    /// Attaches an interactive secondary Deckbook overlay manager with custom window presentation backend.
    pub fn with_overlay_manager(mut self, manager: DeckbookOverlayManager) -> Self {
        self.overlay_manager = Some(manager);
        self
    }

    pub fn deckbook_overlay(&self) -> Option<&DeckbookOverlayCoordinator> {
        self.overlay_manager.as_ref().map(|m| m.coordinator())
    }

    pub fn deckbook_overlay_mut(&mut self) -> Option<&mut DeckbookOverlayCoordinator> {
        self.overlay_manager.as_mut().map(|m| m.coordinator_mut())
    }

    pub fn overlay_manager(&self) -> Option<&DeckbookOverlayManager> {
        self.overlay_manager.as_ref()
    }

    pub fn overlay_manager_mut(&mut self) -> Option<&mut DeckbookOverlayManager> {
        self.overlay_manager.as_mut()
    }

    /// Handles a simulated or hardware mouse click on the secondary Deckbook overlay.
    /// Dispatches the click event and refreshes the presentation surface.
    pub fn handle_overlay_click(
        &mut self,
        screen_x: i32,
        screen_y: i32,
    ) -> Option<DeckbookOverlayEvent> {
        self.overlay_manager.as_mut().map(|m| {
            m.dispatch_click(screen_x, screen_y)
                .unwrap_or(DeckbookOverlayEvent::OutsideClicked)
        })
    }

    /// Executes a sequential ladder logic scan cycle across all overlay cards using the current tags.
    pub fn scan_overlay_ladder_logic(
        &self,
        tags: &mut std::collections::BTreeMap<String, f64>,
        delta_time_ms: f64,
    ) -> Vec<RungEvaluationResult> {
        self.overlay_manager
            .as_ref()
            .map_or_else(Vec::new, |m| m.scan_ladder_logic(tags, delta_time_ms))
    }

    /// Attempts to discover and attach to the target client window.
    /// Automatically arms the active recovery monitor, resizes capture, and probes client memory.
    pub fn attach(&mut self) -> Result<u64, PlatformError> {
        let hwnd = self.window_tracker.find_window(&self.config.target_title)?;
        let bounds = self.window_tracker.get_client_bounds(hwnd)?;
        self.attached_hwnd = Some(hwnd);
        self.client_bounds = bounds;
        self.recovery_monitor.arm_run(0.0);
        self.capture_service =
            CaptureService::new(bounds.2.max(1), bounds.3.max(1), PixelFormat::Bgra8);
        if let Some(sample) = self.client_probe.sample_hwnd(hwnd) {
            if !sample.image_hash.is_empty() || !sample.observed_blocks.is_empty() {
                let _ = self.data_server.validate_fresh_run(0.0, &sample);
            }
        }
        Ok(hwnd)
    }

    /// Detaches from the client window, releasing any active input latches via safe non-idle drain.
    pub fn detach(&mut self) {
        if let Some(hwnd) = self.attached_hwnd {
            let _ = self.actuator.release_all_held(hwnd);
        }
        if let Some(ep) = self.active_episode.take() {
            let finished = ep.finish(
                0.0,
                self.recovery_monitor.safe_stops_completed as u32,
                false,
                self.actuator.is_clean(),
            );
            self.completed_episodes.push(finished);
        }
        let mut events = Vec::new();
        let mut latches = maelstrom_core::maelstrom_vm::InputLatchTracker::new();
        self.recovery_monitor
            .request_safe_stop("runner-detach", &mut latches, &mut events);
        self.attached_hwnd = None;
    }

    pub fn is_attached(&self) -> bool {
        self.attached_hwnd.is_some()
    }

    pub fn attached_hwnd(&self) -> Option<u64> {
        self.attached_hwnd
    }

    pub fn cycle_count(&self) -> u64 {
        self.cycle_counter
    }

    pub fn client_bounds(&self) -> (i32, i32, u32, u32) {
        self.client_bounds
    }

    pub fn actuator(&self) -> &Arc<FailSafeInputActuator> {
        &self.actuator
    }

    pub fn engine(&self) -> &AutonomousGameEngine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut AutonomousGameEngine {
        &mut self.engine
    }

    pub fn recovery_monitor(&self) -> &RecoveryMonitor {
        &self.recovery_monitor
    }

    pub fn recovery_monitor_mut(&mut self) -> &mut RecoveryMonitor {
        &mut self.recovery_monitor
    }

    pub fn capture_service(&self) -> &CaptureService {
        &self.capture_service
    }

    pub fn set_capture_request(&mut self, request: CaptureAppropriationRequest) {
        self.capture_request = request;
    }

    pub fn last_appropriated_capture(&self) -> Option<&AppropriatedCaptureBundle> {
        self.last_appropriated.as_ref()
    }

    pub fn data_server(&self) -> &MaelstromDataServer {
        &self.data_server
    }

    pub fn data_server_mut(&mut self) -> &mut MaelstromDataServer {
        &mut self.data_server
    }

    pub fn last_broadcast(&self) -> &BroadcastSnapshot {
        self.data_server.latest_snapshot()
    }

    pub fn subscribe_broadcasts(&mut self) -> std::sync::mpsc::Receiver<BroadcastSnapshot> {
        self.data_server.subscribe()
    }

    /// Validates client-reported memory descriptors on every fresh run, detecting memory shifts
    /// and defragmenting available memory before exposing mapped data via broadcast.
    pub fn validate_fresh_run_memory(
        &mut self,
        now_ms: f64,
        sample: &ClientMemorySample,
    ) -> MemoryValidationReport {
        self.recovery_monitor.arm_run(now_ms);
        self.data_server.validate_fresh_run(now_ms, sample)
    }

    /// Plans a Google-Maps style multi-hop route from current zone (`Here`) to `destination_x`,
    /// smooths the polyline via Catmull-Rom spline + `KinematicLimits` S-curve speed profile,
    /// initializes episode experience recording, and sets the navigation path.
    pub fn route_to(&mut self, destination_x: &str, now_ms: f64) -> Result<RoutePlan, String> {
        let here = self.engine.current_zone().to_string();
        let plan = self.data_server.router.route(&here, destination_x)?;
        self.active_route_plan = Some(plan.clone());
        self.route_hop_cursor = 0;
        self.route_hop_started_ms = now_ms;
        self.route_hop_start_pose = None;
        self.route_hop_last_pose = None;
        self.previous_resolved_heading = None;
        self.last_direction = None;
        self.last_adaptive_steering = None;

        let mut cursor = Pose2D::new(0.0, 0.0, 0.0);
        let mut raw_waypoints = Vec::with_capacity(plan.hops.len() + 1);
        raw_waypoints.push(Vec2D::new(0.0, 0.0));
        let mut planned_distance = 0.0;
        for hop in &plan.hops {
            let rad = hop.heading_deg.to_radians();
            cursor.x += hop.distance_units * rad.cos();
            cursor.y += hop.distance_units * rad.sin();
            planned_distance += hop.distance_units.max(0.0);
            raw_waypoints.push(Vec2D::new(cursor.x, cursor.y));
        }

        let prof = self.profile_registry.active_profile();
        self.active_speed_profile = if raw_waypoints.len() >= 2 {
            plan_speed_profile(&raw_waypoints, 4, &KinematicLimits::default()).unwrap_or_default()
        } else {
            Vec::new()
        };

        let nav_points: Vec<Vec2D> = if !self.active_speed_profile.is_empty() {
            self.active_speed_profile.iter().map(|s| s.point).collect()
        } else {
            raw_waypoints.into_iter().skip(1).collect()
        };

        let ep_id = format!(
            "ep-{}-{}",
            self.cycle_counter,
            self.completed_episodes.len() + 1
        );
        self.active_episode = Some(EpisodeRecorder::start(
            ep_id,
            prof.version,
            plan.origin.clone(),
            plan.destination.clone(),
            planned_distance,
            now_ms,
        ));
        if !nav_points.is_empty() {
            self.engine.set_navigation_path(nav_points, now_ms);
        }
        Ok(plan)
    }

    pub fn active_speed_profile(&self) -> &[SpeedProfileSample] {
        &self.active_speed_profile
    }

    pub fn last_adaptive_steering(&self) -> Option<&maelstrom_core::steering::SteeringCommand> {
        self.last_adaptive_steering.as_ref()
    }

    pub fn active_route_plan(&self) -> Option<&RoutePlan> {
        self.active_route_plan.as_ref()
    }

    pub fn route_training_samples(&self) -> &[MotionTrainingSample] {
        &self.data_server.router.training_samples
    }

    pub fn unmeasured_route_hop_arrivals(&self) -> u64 {
        self.unmeasured_route_hop_arrivals
    }

    /// Returns `true` only when `MaelstromDataServer` is not in a draining/verification/quarantine
    /// recovery hold.
    pub fn truth_constraints_clear(&self) -> bool {
        let truth = self.data_server.latest_snapshot();
        !matches!(
            truth.recovery_phase,
            RecoveryPhase::DrainingNonIdle
                | RecoveryPhase::QuietVerification
                | RecoveryPhase::Quarantined
        )
    }

    pub fn last_direction(&self) -> Option<&DirectionResolution> {
        self.last_direction.as_ref()
    }

    pub fn profile_registry(&self) -> &MovementProfileRegistry {
        &self.profile_registry
    }

    pub fn profile_registry_mut(&mut self) -> &mut MovementProfileRegistry {
        &mut self.profile_registry
    }

    pub fn completed_episodes(&self) -> &[EpisodeRecord] {
        &self.completed_episodes
    }

    pub fn flight_recorder(&self) -> &FlightRecorderBuffer {
        &self.flight_recorder
    }

    pub fn shadow_report(&self) -> ShadowComparisonReport {
        self.shadow_observer.report()
    }

    pub fn set_shadow_mode(&mut self, enabled: bool) {
        self.shadow_mode_enabled = enabled;
    }

    pub fn last_sensor_vote(&self) -> Option<&ChannelVoteResult> {
        self.last_sensor_vote.as_ref()
    }

    pub fn last_innovation_verdict(&self) -> Option<&InnovationGateVerdict> {
        self.last_innovation_verdict.as_ref()
    }

    pub fn incident_dumps(&self) -> &[(String, Vec<FlightRecorderFrame>)] {
        &self.incident_dumps
    }

    pub fn w101_timers(&self) -> &W101TimerAndRegenMonitor {
        &self.w101_timers
    }

    pub fn w101_timers_mut(&mut self) -> &mut W101TimerAndRegenMonitor {
        &mut self.w101_timers
    }

    pub fn w101_timer_snapshot(&self, now_ms: f64) -> W101TimerSnapshot {
        self.w101_timers.snapshot(now_ms)
    }

    pub fn reflex_skips(&self) -> u64 {
        self.reflex_skips
    }

    /// Adaptive tick interval: 15ms during active combat/routing/recovery, 100ms in steady Idle.
    pub fn recommended_tick_ms(&self) -> u64 {
        let active_ui = self
            .last_ui_tree
            .as_ref()
            .is_some_and(|t| t.in_combat || !t.native_idle);
        if self.active_route_plan.is_some() || self.recovery_monitor.is_active() || active_ui {
            15
        } else {
            100
        }
    }

    pub fn set_interaction_policy(&mut self, policy: BackendInteractionPolicy) {
        self.interaction_policy = policy;
    }

    pub fn authorize_interaction(&self, channel: InteractionChannel) -> InteractionDecision {
        let build_matched = self
            .data_server
            .memory_registry
            .observed_candidate
            .is_none();
        InteractionLayer::authorize(channel, &self.interaction_policy, build_matched)
    }

    pub fn set_continuous_data_supply(&mut self, enabled: bool, memory_probe_interval_ticks: u64) {
        self.continuous_data_supply = enabled;
        self.memory_probe_interval_ticks = memory_probe_interval_ticks.max(1);
    }

    pub fn last_ui_tree(&self) -> Option<&UiTreeTelemetrySnapshot> {
        self.last_ui_tree.as_ref()
    }

    pub fn triggered_outputs(&self) -> Vec<TriggeredOutput> {
        self.trigger_bus.recent()
    }

    pub fn drain_triggered_outputs(&mut self) -> Vec<TriggeredOutput> {
        self.trigger_bus.drain()
    }

    pub fn accept_build_hash(&mut self, approved_hash: impl Into<String>) {
        self.data_server
            .memory_registry
            .accept_build_hash(approved_hash);
    }

    /// Ingests live UI-tree and passive read-only hook/diagnostic KV observations,
    /// immediately evaluating edge triggers and updating the continuous runtime state.
    pub fn ingest_ui_tree_snapshot(&mut self, snapshot: UiTreeTelemetrySnapshot) -> usize {
        if !snapshot.zone.is_empty() {
            self.set_current_zone(&snapshot.zone);
        }
        let ts = snapshot.timestamp_ms;
        let in_combat = snapshot.in_combat;
        let native_idle = snapshot.native_idle;
        let agreed = self.last_sensor_vote.as_ref().map_or(true, |v| v.agreed);
        let candidate_hash = self
            .data_server
            .memory_registry
            .observed_candidate
            .as_ref()
            .map(|c| c.observed_hash.clone());
        self.trigger_bus.evaluate(
            ts,
            self.engine.current_zone(),
            in_combat,
            native_idle,
            agreed,
            None,
            Some(&snapshot),
            candidate_hash.as_deref(),
        );
        self.last_ui_tree = Some(snapshot);
        self.trigger_bus.recent().len()
    }

    pub fn score_latest_episode(&self) -> Result<EpisodeScore, &'static str> {
        let ep = self
            .completed_episodes
            .last()
            .ok_or("No completed episode available to score")?;
        EpisodeScorer::score(ep)
    }

    pub fn record_route_training_sample(&mut self, sample: MotionTrainingSample) {
        self.data_server.router.record_training_sample(sample);
    }

    /// Prevents panic-stops while non-idle: releases all held keys/buttons and routes
    /// through `RecoveryMonitor` rather than leaving latches or state dirty.
    pub fn safe_stop(&mut self, reason: &str, now_ms: f64) -> RecoveryPhase {
        if let Some(hwnd) = self.attached_hwnd {
            let _ = self.actuator.release_all_held(hwnd);
        }
        if !self.flight_recorder.is_empty() {
            self.incident_dumps.push((
                reason.to_string(),
                self.flight_recorder.dump_snapshot(reason),
            ));
        }
        self.engine.supervisor_mut().explicit_pause(now_ms);
        let mut events = Vec::new();
        let mut latches = maelstrom_core::maelstrom_vm::InputLatchTracker::new();
        self.recovery_monitor
            .request_safe_stop(reason, &mut latches, &mut events);
        self.recovery_monitor.phase
    }

    /// Commands the supervisory dispatch gate to enter Running state and arms recovery.
    pub fn start(&mut self, now_ms: f64) {
        self.recovery_monitor.arm_run(now_ms);
        self.engine.supervisor_mut().start(now_ms);
    }

    /// Sets an explicit pause latch on the supervisor and engages non-idle recovery drain.
    pub fn pause(&mut self, now_ms: f64) {
        if let Some(hwnd) = self.attached_hwnd {
            let _ = self.actuator.release_all_held(hwnd);
        }
        let mut events = Vec::new();
        let mut latches = maelstrom_core::maelstrom_vm::InputLatchTracker::new();
        self.recovery_monitor
            .request_safe_stop("supervisor-pause", &mut latches, &mut events);
        self.engine.supervisor_mut().explicit_pause(now_ms);
    }

    /// Latches a permanent hard stop on the supervisor after releasing latches into recovery.
    pub fn stop(&mut self, now_ms: f64) {
        if let Some(hwnd) = self.attached_hwnd {
            let _ = self.actuator.release_all_held(hwnd);
        }
        let mut events = Vec::new();
        let mut latches = maelstrom_core::maelstrom_vm::InputLatchTracker::new();
        self.recovery_monitor
            .request_safe_stop("supervisor-stop", &mut latches, &mut events);
        self.engine.supervisor_mut().stop(now_ms);
    }

    /// Sets the active world navigation waypoint path.
    pub fn set_navigation_path(&mut self, waypoints: Vec<Vec2D>, now_ms: f64) {
        self.engine.set_navigation_path(waypoints, now_ms);
    }

    /// Sets the character's current active zone.
    pub fn set_current_zone(&mut self, zone: impl Into<String>) {
        self.engine.set_current_zone(zone);
    }

    /// Loads a multi-step quest chain DAG and plans the initial navigation route.
    pub fn load_quest_chain(
        &mut self,
        chain: QuestChain,
        current_pose: Option<&Pose2D>,
        now_ms: f64,
    ) -> Result<QuestRoute, String> {
        self.engine
            .load_quest_chain(chain, current_pose, now_ms)
            .cloned()
    }

    /// Loads a specific quest fact and plans the navigation route.
    pub fn load_quest_route(
        &mut self,
        fact: &W101QuestFact,
        current_pose: Option<&Pose2D>,
        now_ms: f64,
    ) -> Result<QuestRoute, String> {
        self.engine
            .load_quest_route(fact, current_pose, now_ms)
            .cloned()
    }

    #[inline]
    pub fn available_potions(&self) -> u32 {
        self.engine.available_potions()
    }

    #[inline]
    pub fn set_available_potions(&mut self, count: u32) {
        self.engine.set_available_potions(count);
    }

    #[inline]
    pub fn active_mark_zone(&self) -> Option<&str> {
        self.engine.active_mark_zone()
    }

    #[inline]
    pub fn active_deck_profile(&self) -> DeckProfileTag {
        self.engine.active_deck_profile()
    }

    #[inline]
    pub fn quiver(&self) -> &SideboardQuiver {
        self.engine.quiver()
    }

    #[inline]
    pub fn quiver_mut(&mut self) -> &mut SideboardQuiver {
        self.engine.quiver_mut()
    }

    #[inline]
    pub fn sideboard_tc_count(&self) -> usize {
        self.engine.sideboard_tc_count()
    }

    #[inline]
    pub fn teleport_gatekeeper(&self) -> &maelstrom_w101::teleport_gatekeeper::TeleportGatekeeper {
        self.engine.teleport_gatekeeper()
    }

    #[inline]
    pub fn teleport_gatekeeper_mut(
        &mut self,
    ) -> &mut maelstrom_w101::teleport_gatekeeper::TeleportGatekeeper {
        self.engine.teleport_gatekeeper_mut()
    }

    #[inline]
    pub fn pet_arbiter(&self) -> &PetAndCantripArbiter {
        self.engine.pet_arbiter()
    }

    #[inline]
    pub fn pet_arbiter_mut(&mut self) -> &mut PetAndCantripArbiter {
        self.engine.pet_arbiter_mut()
    }

    #[inline]
    pub fn pet_morale(&self) -> (u32, u32) {
        self.engine.pet_morale()
    }

    #[inline]
    pub fn cantrip_energy(&self) -> (u32, u32) {
        self.engine.cantrip_energy()
    }

    #[inline]
    pub fn start_fishing(&mut self, now_ms: f64) {
        self.engine.start_fishing(now_ms);
    }

    #[inline]
    pub fn stop_fishing(&mut self) -> Vec<InputEvent> {
        self.engine.stop_fishing()
    }

    #[inline]
    pub fn fishing_orchestrator(&self) -> &FishingSessionOrchestrator {
        self.engine.fishing_orchestrator()
    }

    #[inline]
    pub fn fishing_orchestrator_mut(&mut self) -> &mut FishingSessionOrchestrator {
        self.engine.fishing_orchestrator_mut()
    }

    #[inline]
    pub fn fishing_phase(&self) -> FishingSessionPhase {
        self.engine.fishing_phase()
    }

    #[inline]
    pub fn fishing_stats(&self) -> &FishingSessionStats {
        self.engine.fishing_stats()
    }

    #[inline]
    pub fn start_pet_training(&mut self, current_energy: u32, now_ms: f64) {
        self.engine.start_pet_training(current_energy, now_ms);
    }

    #[inline]
    pub fn stop_pet_training(&mut self) -> Vec<InputEvent> {
        self.engine.stop_pet_training()
    }

    #[inline]
    pub fn pet_pavilion_orchestrator(&self) -> &PetPavilionOrchestrator {
        self.engine.pet_pavilion_orchestrator()
    }

    #[inline]
    pub fn pet_pavilion_orchestrator_mut(&mut self) -> &mut PetPavilionOrchestrator {
        self.engine.pet_pavilion_orchestrator_mut()
    }

    #[inline]
    pub fn pet_training_phase(&self) -> PetTrainingPhase {
        self.engine.pet_training_phase()
    }

    #[inline]
    pub fn start_silver_chest(
        &mut self,
        puzzle_hint: Option<SilverChestPuzzleType>,
        now_ms: f64,
    ) -> Result<(), &'static str> {
        self.engine.start_silver_chest(puzzle_hint, now_ms)
    }

    #[inline]
    pub fn stop_silver_chest(&mut self) -> Vec<InputEvent> {
        self.engine.stop_silver_chest()
    }

    #[inline]
    pub fn silver_chest_orchestrator(&self) -> &SilverChestOrchestrator {
        self.engine.silver_chest_orchestrator()
    }

    #[inline]
    pub fn silver_chest_orchestrator_mut(&mut self) -> &mut SilverChestOrchestrator {
        self.engine.silver_chest_orchestrator_mut()
    }

    #[inline]
    pub fn silver_chest_phase(&self) -> &SilverChestPhase {
        self.engine.silver_chest_phase()
    }

    #[inline]
    pub fn total_reagents_harvested(&self) -> u32 {
        self.engine.total_reagents_harvested()
    }

    #[inline]
    pub fn total_wooden_chests_opened(&self) -> u32 {
        self.engine.total_wooden_chests_opened()
    }

    #[inline]
    pub fn total_crown_purchases_blocked(&self) -> u32 {
        self.engine.total_crown_purchases_blocked()
    }

    /// Starts an autonomous crafting synthesis session on the underlying engine.
    pub fn start_crafting(&mut self, recipe: CraftingRecipe, station: CraftingStationKind) {
        self.engine.start_crafting(recipe, station);
    }

    /// Stops any active crafting session on the underlying engine.
    pub fn stop_crafting(&mut self) {
        self.engine.stop_crafting();
    }

    #[inline]
    pub fn total_items_crafted(&self) -> u32 {
        self.engine.total_items_crafted()
    }

    /// Starts autonomous gardening maintenance on the underlying engine.
    pub fn start_gardening(&mut self) {
        self.engine.start_gardening();
    }

    /// Stops autonomous gardening maintenance on the underlying engine.
    pub fn stop_gardening(&mut self) {
        self.engine.stop_gardening();
    }

    #[inline]
    pub fn total_elder_harvests(&self) -> u32 {
        self.engine.total_elder_harvests()
    }

    /// Starts an autonomous castle housing & plot session on the underlying engine.
    pub fn start_housing_plot(&mut self, seed_spec: Option<SeedSpecification>) {
        self.engine.start_housing_plot(seed_spec);
    }

    /// Stops any active housing & plot session on the underlying engine.
    pub fn stop_housing_plot(&mut self) {
        self.engine.stop_housing_plot();
    }

    #[inline]
    pub fn total_plots_tilled(&self) -> u32 {
        self.engine.total_plots_tilled()
    }

    #[inline]
    pub fn total_seeds_planted(&self) -> u32 {
        self.engine.total_seeds_planted()
    }

    /// Starts an autonomous Castle Magic & estate session on the underlying engine.
    pub fn start_castle_magic(&mut self) {
        self.engine.start_castle_magic();
    }

    /// Stops any active Castle Magic session on the underlying engine.
    pub fn stop_castle_magic(&mut self) -> Vec<InputEvent> {
        self.engine.stop_castle_magic()
    }

    #[inline]
    pub fn total_triggers_actuated(&self) -> u32 {
        self.engine.total_triggers_actuated()
    }

    #[inline]
    pub fn total_tapestry_teleports(&self) -> u32 {
        self.engine.total_tapestry_teleports()
    }

    /// Registers and starts an end-to-end `CombatFarmingLoop` subsystem if not already active.
    pub fn start_combat_farming(&mut self, max_battles: Option<u32>) {
        if self
            .engine
            .subsystem_telemetry()
            .iter()
            .any(|t| t.subsystem_name == "combat_farming_loop" && t.is_active)
        {
            return;
        }
        let w = self.client_bounds.2.max(1);
        let h = self.client_bounds.3.max(1);
        let combat = CombatSessionOrchestrator::new(
            CombatOrchestratorConfig::default(),
            CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
            NormalizedInteractionScaler::new(InteractionViewport::new(w, h)),
            0x20261124,
        );
        let vitals = VitalsRecoveryManager::new(VitalsRecoveryConfig::default());
        let mut loop_eng = CombatFarmingLoop::new(
            FarmingTargetMode::StreetMobPatrol {
                patrol_point: (0.0, 0.0),
                radius: 5.0,
            },
            max_battles,
            combat,
            vitals,
        );
        loop_eng.start();
        self.sync_capabilities();
        self.engine.register_subsystem(Box::new(loop_eng));
    }

    /// Hands the data service's master registry to the engine whenever it has changed, so a
    /// module withdrawn there stops being called from the next tick.
    fn sync_capabilities(&mut self) {
        let live = self.data_server.categorized.modules();
        if self.engine.capabilities() != live {
            self.engine.adopt_capabilities(live);
        }
    }

    /// Evaluates the 7 canonical Wizard101 combat hand slots from a BGRA8 frame.
    pub fn inspect_combat_hand_from_frame(
        buffer: &[u8],
        width: u32,
        height: u32,
    ) -> Vec<HandSlotObservation> {
        let mut rects = Vec::with_capacity(7);
        for slot in 0..7 {
            if let Ok(r) = NormalizedCombatLayout::card_bounds(slot, 7) {
                rects.push(r);
            }
        }
        inspect_combat_hand_slots(buffer, width, height, &rects)
    }

    /// Synthesizes fallback `CombatCardCandidate`s from occupied BGRA8 hand slots when memory
    /// telemetry is absent. Only `is_castable` slots carry `pip_cost = 0` so grayed-out slots are
    /// skipped while keeping `slot_index < hand.len()` valid for `NormalizedCombatLayout`.
    pub fn inspect_castable_hand_candidates(
        buffer: &[u8],
        width: u32,
        height: u32,
    ) -> Vec<CombatCardCandidate> {
        let obs = Self::inspect_combat_hand_from_frame(buffer, width, height);
        let Some(last_occupied) = obs.iter().rposition(|o| o.is_occupied) else {
            return Vec::new();
        };
        obs.into_iter()
            .take(last_occupied + 1)
            .map(|slot| {
                let (card_type, dmg, cost) = if !slot.is_occupied || !slot.is_castable {
                    (SpellCardType::DamageSingle, 1.0, 99)
                } else if slot.is_enchanted {
                    (SpellCardType::DamageAoE, 350.0, 0)
                } else {
                    (SpellCardType::DamageSingle, 200.0, 0)
                };
                CombatCardCandidate::new(
                    slot.slot_index,
                    format!("PixelSlot{}", slot.slot_index),
                    MagicSchool::Fire,
                    cost,
                    card_type,
                )
                .with_damage(dmg)
            })
            .collect()
    }

    /// Performs zero-copy 3x3 pane analysis on an already-appropriated `AppropriatedCaptureBundle`,
    /// falling back to `raw_buffer` slices only for any pane not included in the bundle.
    pub fn extract_visual_observation_from_bundle(
        &mut self,
        raw_buffer: &[u8],
        width: u32,
        height: u32,
        bundle: Option<&AppropriatedCaptureBundle>,
    ) -> VisualReflexInput {
        let bpp = PixelFormat::Bgra8.bytes_per_pixel();
        let expected_len = (width as usize) * (height as usize) * bpp;
        if raw_buffer.len() < expected_len || width == 0 || height == 0 {
            return VisualReflexInput::default();
        }

        let slice_for = |pane: GridPane3x3| -> PaneSlice<'_> {
            if let Some(p) = bundle.and_then(|b| b.pane(pane)) {
                p.as_pane_slice(PixelFormat::Bgra8)
            } else {
                let (x, y, w, h) = pane.normalized_bounds().to_pixel_rect(width, height);
                PaneSlice {
                    pane,
                    x,
                    y,
                    width: w,
                    height: h,
                    parent_width: width,
                    format: PixelFormat::Bgra8,
                    parent_buffer: raw_buffer,
                }
            }
        };

        let center_slice = slice_for(GridPane3x3::Center);
        let (is_loading, _, _) = self.reflex_engine.loading_detector.evaluate(&center_slice);
        let motion = self
            .reflex_engine
            .quiet_estimator
            .compute_motion(&center_slice);
        let interact_prompt = self
            .reflex_engine
            .interact_detector
            .detect_prompt(&center_slice)
            .prompt_visible;

        let bottom_center_slice = slice_for(GridPane3x3::BottomCenter);
        let combat_state = self
            .reflex_engine
            .combat_detector
            .detect_combat_ui(&bottom_center_slice);
        let dialogue_state = self
            .reflex_engine
            .dialogue_detector
            .detect_dialogue(&bottom_center_slice);

        let in_combat = combat_state.deck_visible && !dialogue_state.dialogue_visible;
        let in_dialogue = dialogue_state.dialogue_visible;

        let bottom_left_slice = slice_for(GridPane3x3::BottomLeft);
        let health_reading = self
            .reflex_engine
            .health_gauge
            .estimate_fill(&bottom_left_slice, NormalizedRect::new(0.1, 0.1, 0.9, 0.9));

        let bottom_right_slice = slice_for(GridPane3x3::BottomRight);
        let mana_reading = self
            .reflex_engine
            .mana_gauge
            .estimate_fill(&bottom_right_slice, NormalizedRect::new(0.1, 0.1, 0.9, 0.9));

        let health_ratio =
            (health_reading.confidence >= 0.5).then_some(health_reading.fill_ratio as f64);
        let mana_ratio = (mana_reading.confidence >= 0.5).then_some(mana_reading.fill_ratio as f64);

        VisualReflexInput::new(
            in_combat,
            is_loading,
            motion.is_quiet,
            health_ratio,
            mana_ratio,
        )
        .with_dialogue(interact_prompt, in_dialogue)
    }

    /// Performs zero-copy 3x3 pane analysis on a raw BGRA8 frame buffer.
    pub fn extract_visual_observation(
        &mut self,
        buffer: &[u8],
        width: u32,
        height: u32,
    ) -> VisualReflexInput {
        self.extract_visual_observation_from_bundle(buffer, width, height, None)
    }

    /// Advances the platform runtime runner by host clock time `now_ms`.
    ///
    /// Executes the full perception-decision-actuation loop:
    /// 1. Window attachment and foreground focus check.
    /// 2. Zero-copy screen capture and visual reflex feature extraction.
    /// 3. Autonomous engine decision stepping and supervisory gating.
    /// 4. Fail-safe input actuation dispatch with key tracking and emergency cleanup.
    pub fn tick(
        &mut self,
        now_ms: f64,
        current_pose: Option<&Pose2D>,
        hazards: &[MobHazard],
        pips: Option<&CombatPips>,
        hand: Option<&[CombatCardCandidate]>,
        player: Option<&CombatantState>,
        enemies: Option<&[CombatantState]>,
        human_mouse_moved: bool,
        verified: bool,
    ) -> PlatformCycleReport {
        self.cycle_counter += 1;
        self.sync_capabilities();

        // 1. Manage window attachment
        if self.attached_hwnd.is_none() && self.config.auto_attach {
            let _ = self.attach();
        }

        let hwnd = match self.attached_hwnd {
            Some(h) => h,
            None => {
                // Not attached: cannot be verified without a bound client window (E-005b).
                let _ = verified;
                let effective_verified = false;
                let visual = VisualReflexInput::default();
                let output = self.engine.step(
                    now_ms,
                    visual,
                    current_pose,
                    hazards,
                    pips,
                    hand,
                    player,
                    enemies,
                    false, // is_focused
                    human_mouse_moved,
                    effective_verified,
                );

                let mut overlay_dock_visible = false;
                let mut overlay_book_expanded = false;
                let mut overlay_surface_rendered = false;
                if let Some(ref mut manager) = self.overlay_manager {
                    let dpi = manager.coordinator().dpi;
                    manager
                        .coordinator_mut()
                        .tick(false, true, 0, PhysicalRect::default(), dpi);
                    overlay_surface_rendered = manager.sync_and_render().unwrap_or(false);
                    overlay_dock_visible = manager.coordinator().is_dock_visible;
                    overlay_book_expanded = manager.coordinator().is_book_expanded;
                }

                let mut offline_facts = self.w101_timers.to_broadcast_kv(now_ms);
                offline_facts.insert(
                    "truth_provider".to_string(),
                    "data_service_first".to_string(),
                );
                offline_facts.insert("engine_state".to_string(), format!("{:?}", output.state));
                let _ = self.data_server.publish_tick(
                    now_ms,
                    self.engine.current_zone(),
                    current_pose.map(|p| [p.x, p.y, p.yaw_rad]),
                    visual.in_combat,
                    visual.health_ratio,
                    visual.mana_ratio,
                    output.available_potions,
                    &self.recovery_monitor,
                    None,
                    WrapperCyclePhase::Idle,
                    0,
                    None,
                    self.capture_service.stats(),
                    offline_facts,
                );

                self.flight_recorder.record(FlightRecorderFrame {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    zone: self.engine.current_zone().to_string(),
                    pose_xy: current_pose.map(|p| (p.x, p.y)),
                    yaw_rad: current_pose.map(|p| p.yaw_rad),
                    predicted_heading_rad: None,
                    rationale: "unattached-offline-tick".to_string(),
                    recovery_phase: self.recovery_monitor.phase,
                    sensor_agreed: true,
                    action_count: 0,
                    incident_tag: None,
                });

                return PlatformCycleReport {
                    cycle_number: self.cycle_counter,
                    timestamp_ms: now_ms,
                    hwnd: None,
                    client_bounds: self.client_bounds,
                    is_focused: false,
                    focus_state: None,
                    capture_ok: false,
                    verified: effective_verified,
                    visual,
                    engine_state: output.state,
                    supervisor_state: output.supervisor_state,
                    dispatched_events_count: 0,
                    held_keys_count: self.actuator.held_key_count(),
                    held_buttons_count: self.actuator.held_button_count(),
                    is_clean: self.actuator.is_clean(),
                    combat_round: output.combat_round,
                    combat_phase: output.combat_phase,
                    combat_decision: output.combat_decision,
                    combat_action_submitted: output.combat_action_submitted,
                    dialogue_state: output.dialogue_state,
                    active_quest: self.engine.active_quest().cloned(),
                    current_zone: self.engine.current_zone().to_string(),
                    active_route: self.engine.active_route().cloned(),
                    objective_progress: output.objective_progress,
                    objective_satisfied: output.objective_satisfied,
                    current_waypoint_index: output.current_waypoint_index,
                    is_arrived: output.is_arrived,
                    available_potions: output.available_potions,
                    is_vitals_recovering: output.is_vitals_recovering,
                    active_mark_zone: output.active_mark_zone,
                    active_deck_profile: output.active_deck_profile,
                    sideboard_tc_count: output.sideboard_tc_count,
                    tc_demand: output.tc_demand,
                    pet_will_cast_active: output.pet_decision.is_some(),
                    cantrip_energy: self.engine.cantrip_energy(),
                    fishing_phase: output.fishing_phase,
                    fishing_stats: self.engine.fishing_stats().clone(),
                    pet_training_phase: output.pet_training_phase,
                    pet_pavilion_runs_completed: self
                        .engine
                        .pet_pavilion_orchestrator()
                        .total_runs_completed(),
                    silver_chest_phase: output.silver_chest_phase,
                    silver_chests_opened: self
                        .engine
                        .silver_chest_orchestrator()
                        .total_chests_opened(),
                    total_reagents_harvested: self.engine.total_reagents_harvested(),
                    total_wooden_chests_opened: self.engine.total_wooden_chests_opened(),
                    total_crown_purchases_blocked: self.engine.total_crown_purchases_blocked(),
                    crown_purchase_blocked: false,
                    bazaar_crafting_phase: output.bazaar_crafting_phase,
                    total_items_crafted: self.engine.total_items_crafted(),
                    gardening_phase: output.gardening_phase,
                    total_mature_harvests: self.engine.total_mature_harvests(),
                    total_elder_harvests: self.engine.total_elder_harvests(),
                    housing_phase: output.housing_phase,
                    total_plots_tilled: self.engine.total_plots_tilled(),
                    total_seeds_planted: self.engine.total_seeds_planted(),
                    castle_magic_phase: output.castle_magic_phase,
                    total_triggers_actuated: self.engine.total_triggers_actuated(),
                    total_tapestry_teleports: self.engine.total_tapestry_teleports(),
                    subsystems: self.engine.subsystem_telemetry(),
                    overlay_dock_visible,
                    overlay_book_expanded,
                    overlay_surface_rendered,
                };
            }
        };

        // 2. Refresh client bounds & run read-only screen capture BEFORE FocusSupervisor::step
        // so capture failure / empty frames count as unverified cycles for the runaway watchdog (E-005b).
        if let Ok(bounds) = self.window_tracker.get_client_bounds(hwnd) {
            self.client_bounds = bounds;
        }

        let capture_res = self.screen_capturer.capture_client_area(hwnd);
        let (visual, capture_ok) = match capture_res {
            Ok(ref buf) => {
                let w = self.client_bounds.2.max(1);
                let h = self.client_bounds.3.max(1);
                let expected_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
                if buf.is_empty() || buf.len() < expected_bytes {
                    self.last_appropriated = None;
                    (VisualReflexInput::default(), false)
                } else {
                    let bundle = self.capture_service.appropriate(
                        &self.capture_request,
                        buf,
                        w,
                        h,
                        PixelFormat::Bgra8,
                        (now_ms.max(0.0) * 1000.0) as u64,
                    );
                    let any_dirty = bundle.as_ref().map_or(true, |b| {
                        b.grid_panes.is_empty() || b.grid_panes.iter().any(|p| p.dirty)
                    });
                    let v = if !any_dirty {
                        if let Some(cached) = self.last_visual_reflex {
                            self.reflex_skips += 1;
                            cached
                        } else {
                            let computed = self.extract_visual_observation_from_bundle(
                                buf,
                                w,
                                h,
                                bundle.as_ref(),
                            );
                            self.last_visual_reflex = Some(computed);
                            computed
                        }
                    } else {
                        let computed =
                            self.extract_visual_observation_from_bundle(buf, w, h, bundle.as_ref());
                        self.last_visual_reflex = Some(computed);
                        computed
                    };
                    self.last_appropriated = bundle;
                    (v, true)
                }
            }
            Err(_) => {
                self.last_appropriated = None;
                (VisualReflexInput::default(), false)
            }
        };

        let truth_constraints_clear = self.truth_constraints_clear();
        let effective_verified = verified && capture_ok && truth_constraints_clear;

        // 3. Validate foreground focus & runaway watchdog using effective_verified
        let mut focus_state = None;
        let mut evasive_action = None;
        let is_focused = if let (Some(ref mut focus_sup), Some(ref focus_ctrl)) =
            (&mut self.focus_supervisor, &self.focus_controller)
        {
            let focus_out = focus_sup.step(
                now_ms,
                human_mouse_moved,
                effective_verified,
                &**focus_ctrl,
                self.engine.supervisor_mut(),
            );
            focus_state = Some(focus_out.state);

            if focus_out.should_release_all {
                let _ = self.actuator.release_all_held(hwnd);
            }

            evasive_action = focus_out.evasive_action;

            focus_out.state == FocusState::ActiveLocked
        } else {
            self.window_tracker.is_in_foreground(hwnd)
        };

        let pixel_hand = if hand.is_none() && visual.in_combat && capture_ok {
            if let Ok(ref buf) = capture_res {
                let w = self.client_bounds.2.max(1);
                let h = self.client_bounds.3.max(1);
                let cands = Self::inspect_castable_hand_candidates(buf, w, h);
                if cands.iter().any(|c| c.pip_cost == 0) {
                    cands
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        // Pixels give card slots only. Pips, the wizard and the enemies are not read from them, and
        // are not invented (owner, 2026-12-03: avoid combat if able), so without a host supplying
        // them no card or pass is planned. Flee still acts on observed health.
        let has_pixel_hand = !pixel_hand.is_empty();

        // 3b. Dual-channel aerospace voter (Memory vs Visual HUD) + Kinematic Innovation Gate
        let mem_channel = if hand.is_some() || player.is_some() {
            "Combat"
        } else if effective_verified {
            "Idle"
        } else {
            "Unknown"
        };
        let vis_channel = if visual.is_loading {
            "Loading"
        } else if visual.in_combat {
            "Combat"
        } else {
            "Idle"
        };
        let sensor_vote = DualChannelVoter::vote(mem_channel, vis_channel);
        self.last_sensor_vote = Some(sensor_vote.clone());
        if !sensor_vote.agreed && !self.flight_recorder.is_empty() {
            self.incident_dumps.push((
                "sensor-disagreement".to_string(),
                self.flight_recorder.dump_snapshot("sensor-disagreement"),
            ));
        }

        let gated_pose = if let Some(pose) = current_pose {
            let verdict = self.innovation_gate.evaluate(pose.x, pose.y, now_ms);
            self.last_innovation_verdict = Some(verdict.clone());
            if verdict.accepted {
                Some(pose)
            } else {
                self.incident_dumps.push((
                    "innovation-outlier".to_string(),
                    self.flight_recorder.dump_snapshot("innovation-outlier"),
                ));
                None
            }
        } else {
            None
        };

        // 3c. Data Service Truth Provider (Owner): refresh memory/hashes, timers, UI tree,
        // and TriggerBus BEFORE any executive call so the executable borrows verified truth first.
        if self.continuous_data_supply
            && self
                .authorize_interaction(InteractionChannel::BackendMemoryRead)
                .allowed
            && (self.cycle_counter == 1
                || self.cycle_counter % self.memory_probe_interval_ticks.max(1) == 0)
        {
            if let Some(sample) = self.client_probe.sample_hwnd(hwnd) {
                let _ = self.validate_fresh_run_memory(now_ms, &sample);
            }
        }
        let candidate_hash = self
            .data_server
            .memory_registry
            .observed_candidate
            .as_ref()
            .map(|c| c.observed_hash.clone());
        let native_idle_est = self.last_ui_tree.as_ref().map_or(
            !visual.in_combat && !visual.is_loading && self.recovery_monitor.is_idle_verified(),
            |t| t.native_idle,
        );
        self.trigger_bus.evaluate(
            now_ms,
            self.engine.current_zone(),
            visual.in_combat,
            native_idle_est,
            sensor_vote.agreed,
            visual.health_ratio,
            self.last_ui_tree.as_ref(),
            candidate_hash.as_deref(),
        );
        self.w101_timers.record_vitals(
            now_ms,
            visual.health_ratio,
            visual.mana_ratio,
            visual.in_combat,
        );
        let mut pre_truth_facts = std::collections::BTreeMap::new();
        pre_truth_facts.insert(
            "truth_provider".to_string(),
            "data_service_first".to_string(),
        );
        pre_truth_facts.insert("is_loading".to_string(), visual.is_loading.to_string());
        pre_truth_facts.insert(
            "continuous_data_supply".to_string(),
            self.continuous_data_supply.to_string(),
        );
        pre_truth_facts.insert(
            "triggered_count".to_string(),
            self.trigger_bus.recent().len().to_string(),
        );
        if let Some(ref ch) = candidate_hash {
            pre_truth_facts.insert("build_hash_candidate".to_string(), ch.clone());
        }
        if let Some(ref tree) = self.last_ui_tree {
            pre_truth_facts.insert("ui_tree_scene".to_string(), tree.scene.clone());
            if let Some(ref title) = tree.interaction_title {
                pre_truth_facts.insert("ui_tree_prompt".to_string(), title.clone());
            }
            for (k, v) in &tree.passive_hook_kv {
                pre_truth_facts.insert(format!("hook.{}", k), v.clone());
            }
        }
        for (k, v) in self.w101_timers.to_broadcast_kv(now_ms) {
            pre_truth_facts.insert(k, v);
        }
        let pre_capture_stats = self.capture_service.stats();
        let pre_cycle_ph = if self.recovery_monitor.is_active() {
            WrapperCyclePhase::GamePart
        } else {
            WrapperCyclePhase::Idle
        };
        let pre_dest = self
            .active_route_plan
            .as_ref()
            .map(|r| r.destination.clone());
        let pre_pos = current_pose.map(|p| [p.x, p.y, p.yaw_rad]);
        let _ = self.data_server.publish_tick(
            now_ms,
            self.engine.current_zone(),
            pre_pos,
            visual.in_combat,
            visual.health_ratio,
            visual.mana_ratio,
            0,
            &self.recovery_monitor,
            None,
            pre_cycle_ph,
            0,
            pre_dest,
            pre_capture_stats,
            pre_truth_facts,
        );

        // 4. Executive Game Autonomy Step (Borrower): reads borrowed DataService truth first
        // to verify "requirements met, constraints not triggered" before emitting intentions.
        let truth_constraints_clear = self.truth_constraints_clear();
        let effective_verified = effective_verified && truth_constraints_clear;
        let effective_focus = is_focused && capture_ok && truth_constraints_clear;
        let output: EngineCycleOutput = self.engine.step(
            now_ms,
            visual,
            current_pose,
            hazards,
            pips,
            hand.or(if has_pixel_hand {
                Some(pixel_hand.as_slice())
            } else {
                None
            }),
            player,
            enemies,
            effective_focus,
            human_mouse_moved,
            effective_verified,
        );
        // Keep the frames around the first held engagement; unread vitals mean a reader is broken.
        if output.engagement_held && !self.engagement_was_held && !self.flight_recorder.is_empty() {
            self.incident_dumps.push((
                "vitals-unreadable".to_string(),
                self.flight_recorder.dump_snapshot("vitals-unreadable"),
            ));
        }
        self.engagement_was_held = output.engagement_held;

        // 4b. Closed-loop DirectionField resolution, Shadow Mode observer, Episode recording & MapRouter training
        if let Some(pose) = gated_pose {
            let prof = self.profile_registry.active_profile();
            let goal_heading = if let Some(ref plan) = self.active_route_plan {
                plan.hops
                    .get(self.route_hop_cursor)
                    .map_or(pose.yaw_rad, |h| h.heading_deg.to_radians())
            } else {
                pose.yaw_rad
            };
            let mut influences = Vec::with_capacity(hazards.len());
            let mut min_clearance = f64::INFINITY;
            for (idx, h) in hazards.iter().enumerate() {
                let dx = pose.x - h.x;
                let dy = pose.y - h.y;
                let dist = (dx * dx + dy * dy).sqrt();
                let clearance = (dist - h.radius).max(0.0);
                if clearance < min_clearance {
                    min_clearance = clearance;
                }
                if dist > 1e-6 && clearance < 60.0 {
                    let repel_heading = dy.atan2(dx);
                    let conf = (1.0 - (clearance / 60.0)).clamp(0.1, 1.0);
                    influences.push(DirectionInfluence {
                        name: format!("mob_{}", idx),
                        heading_rad: repel_heading,
                        weight: prof.enemy_repel_weight,
                        confidence: conf,
                        source: "mob_hazard".to_string(),
                    });
                }
            }
            if let Ok(resolved) = DirectionField::resolve(
                goal_heading,
                &influences,
                &prof.field_options,
                self.previous_resolved_heading,
            ) {
                self.previous_resolved_heading = Some(resolved.heading_rad);
                if self.shadow_mode_enabled {
                    self.shadow_observer
                        .record(now_ms, resolved.heading_rad, pose.yaw_rad);
                }
                if !self.active_speed_profile.is_empty() {
                    let ctrl = PurePursuitController::new(prof.lookahead_distance, 3.0, 10.0);
                    self.last_adaptive_steering = Some(ctrl.compute_steering_adaptive(
                        pose,
                        &self.active_speed_profile,
                        Some(resolved.heading_rad),
                    ));
                }
                if let Some(ref mut rec) = self.active_episode {
                    rec.record_step(
                        now_ms,
                        goal_heading,
                        &resolved,
                        influences.len(),
                        min_clearance,
                        0.0,
                        !output.events.is_empty(),
                        effective_verified,
                    );
                }
                self.last_direction = Some(resolved);
            }
        }

        // Advance active MapRouter hop & record training sample ONLY when arrival error is
        // actually measured from innovation-gated poses (E-005f: fail closed, never fabricate 0.0 / true).
        let mut completed_route = false;
        if let Some(ref plan) = self.active_route_plan {
            if self.route_hop_cursor < plan.hops.len() {
                let hop = &plan.hops[self.route_hop_cursor];
                let resolved_zone = self
                    .data_server
                    .router
                    .resolve_node(self.engine.current_zone());
                let zone_matched_destination = resolved_zone.eq_ignore_ascii_case(&hop.to);
                // Only poses seen in the hop's own origin zone are on its coordinates.
                let zone_matched_origin = resolved_zone
                    .eq_ignore_ascii_case(&self.data_server.router.resolve_node(&hop.from));
                if zone_matched_origin && !zone_matched_destination {
                    if let Some(pose) = gated_pose {
                        if self.route_hop_start_pose.is_none() {
                            self.route_hop_start_pose = Some(*pose);
                        }
                        self.route_hop_last_pose = Some(*pose);
                    }
                }
                let hop_arrived = zone_matched_destination
                    || (output.is_arrived && self.route_hop_cursor + 1 == plan.hops.len());
                if hop_arrived {
                    if let (Some(start), Some(end)) =
                        (self.route_hop_start_pose, self.route_hop_last_pose)
                    {
                        if hop.distance_units.is_finite()
                            && hop.heading_deg.is_finite()
                            && start.x.is_finite()
                            && start.y.is_finite()
                            && end.x.is_finite()
                            && end.y.is_finite()
                        {
                            let rad = hop.heading_deg.to_radians();
                            let expected_x = start.x + hop.distance_units * rad.cos();
                            let expected_y = start.y + hop.distance_units * rad.sin();
                            let arrival_error_units =
                                (end.x - expected_x).hypot(end.y - expected_y);
                            // Acceptable arrival tolerance: 15% of planned hop length, clamped to [5, 50] units.
                            let tolerance_units =
                                (hop.distance_units.abs() * 0.15).clamp(5.0, 50.0);
                            let succeeded = arrival_error_units.is_finite()
                                && arrival_error_units <= tolerance_units;
                            let dur = (now_ms - self.route_hop_started_ms).max(50.0);
                            self.data_server
                                .router
                                .record_training_sample(MotionTrainingSample {
                                    from: hop.from.clone(),
                                    to: hop.to.clone(),
                                    observed_duration_ms: dur,
                                    arrival_error_units,
                                    succeeded,
                                });
                        } else {
                            self.unmeasured_route_hop_arrivals += 1;
                        }
                    } else {
                        self.unmeasured_route_hop_arrivals += 1;
                    }
                    self.route_hop_cursor += 1;
                    self.route_hop_started_ms = now_ms;
                    self.route_hop_start_pose = None;
                    self.route_hop_last_pose = None;
                    if self.route_hop_cursor >= plan.hops.len() {
                        completed_route = true;
                    }
                }
            }
        }
        if completed_route {
            self.active_route_plan = None;
            self.active_speed_profile.clear();
            if let Some(ep) = self.active_episode.take() {
                let finished = ep.finish(
                    now_ms,
                    self.recovery_monitor.safe_stops_completed as u32,
                    true,
                    effective_verified && self.actuator.is_clean(),
                );
                self.completed_episodes.push(finished);
            }
        }

        // 5. Fail-safe input actuation dispatch
        let mut dispatched_count = 0;
        for event in &output.events {
            match self.actuator.dispatch_event(hwnd, event) {
                Ok(_) => dispatched_count += 1,
                Err(_) => {
                    // FailSafeInputActuator auto-releases all inputs on error
                    break;
                }
            }
        }

        // 6. Inverted safety retreat override: dispatch evasive key down if active
        if let Some(ref evasive) = evasive_action {
            let _ = self.actuator.dispatch_event(
                hwnd,
                &InputEvent::KeyDown {
                    key_code: evasive.key_code,
                },
            );
        }

        // 7. Update Deckbook overlay manager and render surface if configured
        let mut overlay_dock_visible = false;
        let mut overlay_book_expanded = false;
        let mut overlay_surface_rendered = false;
        if let Some(ref mut manager) = self.overlay_manager {
            let client_rect = PhysicalRect::new(
                self.client_bounds.0,
                self.client_bounds.1,
                self.client_bounds.2,
                self.client_bounds.3,
            );
            let is_minimized = self.client_bounds.2 == 0 || self.client_bounds.3 == 0;
            let foreground_hwnd = if effective_focus { hwnd } else { 0 };
            manager.coordinator_mut().target_hwnd = hwnd;
            let dpi = manager.coordinator().dpi;
            manager
                .coordinator_mut()
                .tick(true, is_minimized, foreground_hwnd, client_rect, dpi);
            overlay_surface_rendered = manager.sync_and_render().unwrap_or(false);
            overlay_dock_visible = manager.coordinator().is_dock_visible;
            overlay_book_expanded = manager.coordinator().is_book_expanded;
        }

        // 7b. Delta-only post-executive DataService update (skip duplicate publish when unchanged)
        if dispatched_count > 0 || completed_route || output.is_arrived {
            let mut broadcast_facts = std::collections::BTreeMap::new();
            broadcast_facts.insert(
                "truth_provider".to_string(),
                "data_service_post".to_string(),
            );
            broadcast_facts.insert("engine_state".to_string(), format!("{:?}", output.state));
            broadcast_facts.insert("is_loading".to_string(), visual.is_loading.to_string());
            for (k, v) in self.w101_timers.to_broadcast_kv(now_ms) {
                broadcast_facts.insert(k, v);
            }
            let active_sub = self
                .engine
                .subsystem_telemetry()
                .into_iter()
                .find(|t| t.is_active)
                .map(|t| t.subsystem_name.to_string());
            let active_dest = self
                .active_route_plan
                .as_ref()
                .map(|r| r.destination.clone());
            let pos_arr = current_pose.map(|p| [p.x, p.y, p.yaw_rad]);
            let capture_stats = self.capture_service.stats();
            let rec_ref = &self.recovery_monitor;
            let cycle_ph = if rec_ref.is_active() {
                WrapperCyclePhase::GamePart
            } else {
                WrapperCyclePhase::Idle
            };
            let _ = self.data_server.publish_tick(
                now_ms,
                self.engine.current_zone(),
                pos_arr,
                visual.in_combat,
                visual.health_ratio,
                visual.mana_ratio,
                output.available_potions,
                rec_ref,
                active_sub,
                cycle_ph,
                0,
                active_dest,
                capture_stats,
                broadcast_facts,
            );
        }

        // 7c. Dead-man's latch watchdog audit & aircraft black-box Flight Recorder WAL
        if !self.actuator.is_clean() && dispatched_count == 0 {
            let _ = self.actuator.release_all_held(hwnd);
            if !self.flight_recorder.is_empty() {
                self.incident_dumps.push((
                    "deadman-latch-watchdog".to_string(),
                    self.flight_recorder.dump_snapshot("deadman-latch-watchdog"),
                ));
            }
        }
        self.flight_recorder.record(FlightRecorderFrame {
            sequence: 0,
            timestamp_ms: now_ms,
            zone: self.engine.current_zone().to_string(),
            pose_xy: current_pose.map(|p| (p.x, p.y)),
            yaw_rad: current_pose.map(|p| p.yaw_rad),
            predicted_heading_rad: self.last_direction.as_ref().map(|d| d.heading_rad),
            rationale: self
                .last_direction
                .as_ref()
                .map_or_else(|| sensor_vote.reason.clone(), |d| d.rationale.clone()),
            recovery_phase: self.recovery_monitor.phase,
            sensor_agreed: sensor_vote.agreed,
            action_count: dispatched_count,
            incident_tag: if !sensor_vote.agreed {
                Some("sensor-disagreement".to_string())
            } else {
                None
            },
        });

        PlatformCycleReport {
            cycle_number: self.cycle_counter,
            timestamp_ms: now_ms,
            hwnd: Some(hwnd),
            client_bounds: self.client_bounds,
            is_focused: effective_focus,
            focus_state,
            capture_ok,
            verified: effective_verified,
            visual,
            engine_state: output.state,
            supervisor_state: output.supervisor_state,
            dispatched_events_count: dispatched_count,
            held_keys_count: self.actuator.held_key_count(),
            held_buttons_count: self.actuator.held_button_count(),
            is_clean: self.actuator.is_clean(),
            combat_round: output.combat_round,
            combat_phase: output.combat_phase,
            combat_decision: output.combat_decision,
            combat_action_submitted: output.combat_action_submitted,
            dialogue_state: output.dialogue_state,
            active_quest: self.engine.active_quest().cloned(),
            current_zone: self.engine.current_zone().to_string(),
            active_route: self.engine.active_route().cloned(),
            objective_progress: output.objective_progress,
            objective_satisfied: output.objective_satisfied,
            current_waypoint_index: output.current_waypoint_index,
            is_arrived: output.is_arrived,
            available_potions: output.available_potions,
            is_vitals_recovering: output.is_vitals_recovering,
            active_mark_zone: output.active_mark_zone,
            active_deck_profile: output.active_deck_profile,
            sideboard_tc_count: output.sideboard_tc_count,
            tc_demand: output.tc_demand,
            pet_will_cast_active: output.pet_decision.is_some(),
            cantrip_energy: self.engine.cantrip_energy(),
            fishing_phase: output.fishing_phase,
            fishing_stats: self.engine.fishing_stats().clone(),
            pet_training_phase: output.pet_training_phase,
            pet_pavilion_runs_completed: self
                .engine
                .pet_pavilion_orchestrator()
                .total_runs_completed(),
            silver_chest_phase: output.silver_chest_phase,
            silver_chests_opened: self
                .engine
                .silver_chest_orchestrator()
                .total_chests_opened(),
            total_reagents_harvested: self.engine.total_reagents_harvested(),
            total_wooden_chests_opened: self.engine.total_wooden_chests_opened(),
            total_crown_purchases_blocked: self.engine.total_crown_purchases_blocked(),
            crown_purchase_blocked: output.crown_purchase_blocked,
            bazaar_crafting_phase: output.bazaar_crafting_phase,
            total_items_crafted: self.engine.total_items_crafted(),
            gardening_phase: output.gardening_phase,
            total_mature_harvests: self.engine.total_mature_harvests(),
            total_elder_harvests: self.engine.total_elder_harvests(),
            housing_phase: output.housing_phase,
            total_plots_tilled: self.engine.total_plots_tilled(),
            total_seeds_planted: self.engine.total_seeds_planted(),
            castle_magic_phase: output.castle_magic_phase,
            total_triggers_actuated: self.engine.total_triggers_actuated(),
            total_tapestry_teleports: self.engine.total_tapestry_teleports(),
            subsystems: self.engine.subsystem_telemetry(),
            overlay_dock_visible,
            overlay_book_expanded,
            overlay_surface_rendered,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus_supervisor::FocusSupervisorConfig;
    use crate::SafeActuatorConfig;
    use maelstrom_core::normalized_interaction::InteractionViewport;
    use maelstrom_w101::combat_turn_evaluator::{MagicSchool, SpellCardType};

    fn build_test_runner(
        window_tracker: Arc<MockWindowTracker>,
        capturer: Arc<MockScreenCapturer>,
    ) -> (PlatformRuntimeRunner, Arc<FailSafeInputActuator>) {
        let (actuator_instance, _) = FailSafeInputActuator::new_mock(SafeActuatorConfig::default());
        let actuator = Arc::new(actuator_instance);

        let config = PlatformRunnerConfig {
            target_title: "WizardGraphicalClient".to_string(),
            auto_attach: true,
            fallback_dimensions: (1280, 720),
        };

        let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 1.25);
        let viewport = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(viewport);

        let runner = PlatformRuntimeRunner::new(
            config,
            window_tracker,
            capturer,
            actuator.clone(),
            AutonomousEngineConfig::default(),
            evaluator,
            scaler,
            OperatingMode::Normal,
            0x20261124,
        );

        (runner, actuator)
    }

    #[test]
    fn engine_follows_the_data_service_registry() {
        let (mut runner, _) = build_test_runner(
            Arc::new(MockWindowTracker::new()),
            Arc::new(MockScreenCapturer::new()),
        );
        runner.tick(0.0, None, &[], None, None, None, None, false, false);
        assert_eq!(
            runner.engine.capabilities(),
            runner.data_server().categorized.modules()
        );
        let combat = maelstrom_w101::combat_session_orchestrator::REGISTRY.module;
        assert!(runner
            .data_server_mut()
            .categorized
            .unregister_module(combat));
        runner.tick(100.0, None, &[], None, None, None, None, false, false);
        assert!(runner
            .engine
            .capabilities()
            .resolve("w101.combat.turn-execution")
            .is_none());
    }

    #[test]
    fn test_runner_auto_attachment_and_initial_cycle() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        // Unattached state
        assert!(!runner.is_attached());
        let report0 = runner.tick(0.0, None, &[], None, None, None, None, false, false);
        assert_eq!(report0.hwnd, None);
        assert_eq!(report0.engine_state, EngineState::SupervisorPaused);

        // Register window
        window_tracker.register_window("WizardGraphicalClient", 0x7007, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        capturer.set_solid_color(1280, 720, 100, 150, 200); // normal non-loading frame

        // Tick at 100ms
        let report1 = runner.tick(100.0, None, &[], None, None, None, None, false, true);
        assert!(runner.is_attached());
        assert_eq!(report1.hwnd, Some(0x7007));
        assert_eq!(report1.client_bounds, (100, 100, 1280, 720));
        assert!(report1.is_focused);
        assert!(actuator.is_clean());
    }

    #[test]
    fn test_runner_free_roam_waypoint_navigation_actuation() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);

        // Start runner supervisor into Running state
        runner.start(0.0);

        // Set path to waypoint at (100, 0)
        runner.set_navigation_path(vec![Vec2D::new(100.0, 0.0)], 0.0);

        // Establish quiet baseline at t=0
        runner.tick(
            0.0,
            Some(&Pose2D::new(0.0, 0.0, 0.0)),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );

        // Advance to t=3000ms: quiet window satisfied -> begins countdown
        runner.tick(
            3000.0,
            Some(&Pose2D::new(0.0, 0.0, 0.0)),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );

        // Advance past resume countdown to t=6100ms
        let pose = Pose2D::new(0.0, 0.0, 0.0);
        let report = runner.tick(
            6100.0,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );

        assert_eq!(report.engine_state, EngineState::FreeRoamNavigation);
        assert!(report.dispatched_events_count > 0);
        assert_eq!(actuator.held_keys(), vec![0x57]); // 'W' key is actively held down during pulse

        // Detaching runner safely cleans up and unlatches all active physical locomotion keys
        runner.detach();
        assert!(actuator.is_clean());
        assert!(!runner.is_attached());
    }

    #[test]
    fn test_runner_combat_preemption_and_deck_detection() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));

        // Create synthetic frame with combat deck parchment in BottomCenter and full vitals
        capturer.set_scene_frame(1280, 720, true, false, 1.0, 1.0);

        // Start runner supervisor into Running state
        runner.start(0.0);

        // Tick runner: should detect combat UI
        let report = runner.tick(100.0, None, &[], None, None, None, None, false, true);
        assert!(report.visual.in_combat);
        assert_eq!(report.engine_state, EngineState::TurnBasedCombat);
        assert!(actuator.is_clean());
    }

    #[test]
    fn test_runner_focus_lost_emergency_pause_and_latch_cleanup() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        capturer.set_solid_color(1280, 720, 80, 120, 160);

        // Window loses foreground focus
        window_tracker.set_foreground(Some(0x9999));

        let report = runner.tick(500.0, None, &[], None, None, None, None, false, true);

        assert!(!report.is_focused);
        assert_eq!(report.engine_state, EngineState::SupervisorPaused);
        assert!(report.is_clean);
        assert!(actuator.is_clean());
        assert!(actuator.verify_cleanup().is_ok());
    }

    #[test]
    fn test_runner_loading_screen_supervisory_pause() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));

        // Black screen (loading / zone transition)
        capturer.set_solid_color(1280, 720, 0, 0, 0);

        let report = runner.tick(200.0, None, &[], None, None, None, None, false, true);

        assert!(report.visual.is_loading);
        assert_eq!(report.engine_state, EngineState::SupervisorPaused);
        assert!(actuator.is_clean());
    }

    #[test]
    fn test_runner_capture_failure_fail_safe_pause() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));

        // Inject capture failure (e.g. window minimizing/closing)
        capturer.set_fail_capture(true);

        let report = runner.tick(300.0, None, &[], None, None, None, None, false, true);

        assert!(!report.is_focused);
        assert_eq!(report.engine_state, EngineState::SupervisorPaused);
        assert!(actuator.is_clean());
    }

    #[test]
    fn test_runner_with_focus_supervisor_snap_and_hold_recovery() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (runner, _) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        capturer.set_solid_color(1280, 720, 100, 150, 200);

        let focus_sup = FocusSupervisor::new(0x7007, FocusSupervisorConfig::default(), 0.0);
        let mut runner = runner.with_focus_supervisor(focus_sup, window_tracker.clone());
        runner.start(0.0);

        // Initial cycle in active locked state
        let rep1 = runner.tick(100.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep1.focus_state, Some(FocusState::ActiveLocked));
        assert!(rep1.is_focused);

        // Focus lost temporarily to 0x9999; runner should snap focus back
        window_tracker.set_foreground(Some(0x9999));
        let rep2 = runner.tick(150.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep2.focus_state, Some(FocusState::ActiveLocked));
        assert!(rep2.is_focused);
        assert_eq!(
            window_tracker.foreground_hwnd.lock().unwrap().unwrap(),
            0x7007
        );
    }

    #[test]
    fn test_runner_with_focus_supervisor_inverted_safety_retreat() {
        use crate::focus_supervisor::{InvertedSafetyPolicy, MockFocusController};

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        capturer.set_solid_color(1280, 720, 100, 150, 200);

        let focus_ctrl = Arc::new(MockFocusController::new(0x7007));
        focus_ctrl.set_foreground(0x9999);
        focus_ctrl.set_snap_success(false); // Snap will fail

        let config = FocusSupervisorConfig {
            snap_grace_ms: 100.0,
            inverted_safety: InvertedSafetyPolicy::HazardEvasiveRetreat {
                retreat_key_code: 0x53, // 'S' key
                retreat_duration_ms: 200.0,
            },
            ..Default::default()
        };
        let focus_sup = FocusSupervisor::new(0x7007, config, 0.0);
        let mut runner = runner.with_focus_supervisor(focus_sup, focus_ctrl);
        runner.start(0.0);

        // First tick within grace period -> SnapHolding
        let rep1 = runner.tick(50.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep1.focus_state, Some(FocusState::SnapHolding));

        // Beyond grace period -> Triggers EvasiveRetreat and dispatches 'S' key pulse
        let rep2 = runner.tick(250.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep2.focus_state, Some(FocusState::EvasiveRetreat));
        assert_eq!(actuator.held_keys(), vec![0x53]);
    }

    #[test]
    fn test_runner_with_focus_supervisor_user_takeover_gentle_yield() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        capturer.set_solid_color(1280, 720, 100, 150, 200);

        let config = FocusSupervisorConfig {
            user_takeover_threshold_ms: 200.0,
            ..Default::default()
        };
        let focus_sup = FocusSupervisor::new(0x7007, config, 0.0);
        let mut runner = runner.with_focus_supervisor(focus_sup, window_tracker);
        runner.start(0.0);

        // User starts moving mouse at 100ms
        runner.tick(100.0, None, &[], None, None, None, None, true, true);

        // User keeps moving mouse through 350ms (> 200ms threshold)
        let rep = runner.tick(350.0, None, &[], None, None, None, None, true, true);
        assert_eq!(rep.focus_state, Some(FocusState::UserTakeover));
        assert!(actuator.is_clean());
        assert!(!rep.is_focused);
    }

    #[test]
    fn test_runner_with_deckbook_overlay_lifecycle() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (runner, _) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        capturer.set_solid_color(1280, 720, 100, 150, 200);

        let overlay = DeckbookOverlayCoordinator::with_default_folio(0x7007);
        let mut runner = runner.with_deckbook_overlay(overlay);

        // Tick when attached and in focus
        let rep1 = runner.tick(100.0, None, &[], None, None, None, None, false, true);
        assert!(rep1.overlay_dock_visible);
        assert!(!rep1.overlay_book_expanded);
        assert!(rep1.overlay_surface_rendered);
        assert!(runner.overlay_manager().unwrap().backend().is_visible());

        // Click dock button to open book
        let dock_bounds = runner.deckbook_overlay().unwrap().dock_bounds();
        let ev1 = runner.handle_overlay_click(dock_bounds.x + 5, dock_bounds.y + 5);
        assert_eq!(
            ev1,
            Some(DeckbookOverlayEvent::ToggleBookRequested { expanded: true })
        );

        // Tick while expanded
        let rep2 = runner.tick(200.0, None, &[], None, None, None, None, false, true);
        assert!(rep2.overlay_dock_visible);
        assert!(rep2.overlay_book_expanded);
        assert!(rep2.overlay_surface_rendered);

        // Test ladder logic scan across overlay folio cards
        let mut tags = std::collections::BTreeMap::new();
        let rungs = runner.scan_overlay_ladder_logic(&mut tags, 50.0);
        assert_eq!(rungs.len(), 0); // default folio has no custom rungs initially

        // Losing focus auto-hides the overlay
        window_tracker.set_foreground(Some(0x9999));
        let rep3 = runner.tick(300.0, None, &[], None, None, None, None, false, true);
        assert!(!rep3.overlay_dock_visible);
        assert!(!rep3.overlay_book_expanded);
        assert!(!rep3.overlay_surface_rendered);
        assert!(!runner.overlay_manager().unwrap().backend().is_visible());
    }

    #[test]
    fn test_runner_interact_prompt_detection_and_key_pulse() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));

        // Create synthetic frame featuring the "Press X to Talk" prompt banner in Center pane
        capturer.set_interact_prompt_frame(1280, 720);

        // Path toward NPC at (0, 50)
        runner.set_navigation_path(vec![Vec2D::new(0.0, 50.0)], 0.0);
        runner.start(0.0);

        // Advance quiet baseline
        let pose = Pose2D::new(0.0, 48.0, 0.0);
        runner.tick(0.0, Some(&pose), &[], None, None, None, None, false, true);
        runner.tick(
            3000.0,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );

        // Tick at 6100ms when resumed
        let report = runner.tick(
            6100.0,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );

        assert!(report.visual.interact_prompt);
        assert_eq!(report.engine_state, EngineState::NpcDialogueInteraction);
        assert!(matches!(
            report.dialogue_state,
            Some(DialogueState::PagingDialogue { .. } | DialogueState::PromptVisible { .. })
        ));
        assert!(report.dispatched_events_count > 0);
        // Actuator should have safely processed the 'X' key press (0x58)
        assert!(actuator.is_clean());
    }

    #[test]
    fn test_runner_dialogue_window_detection_and_advance_pulse() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));

        // Synthetic frame featuring active dialogue box in BottomCenter pane
        capturer.set_dialogue_frame(1280, 720);

        let quest = W101QuestFact::parse_from_text(
            "Enrollment",
            "Talk to Headmaster Ambrose in Wizard City",
            true,
            None,
        )
        .expect("Failed to parse quest fact");
        runner.engine_mut().set_active_quest(quest);
        runner.start(0.0);

        let report = runner.tick(100.0, None, &[], None, None, None, None, false, true);

        assert!(report.visual.in_dialogue);
        assert_eq!(report.engine_state, EngineState::NpcDialogueInteraction);
        assert!(matches!(
            report.dialogue_state,
            Some(DialogueState::PagingDialogue { .. })
        ));
        assert!(report.active_quest.is_some());
        assert_eq!(
            report.active_quest.unwrap().target_entity_or_landmark,
            "Headmaster Ambrose"
        );
        assert!(actuator.is_clean());
    }

    #[test]
    fn test_runner_combat_session_phase_and_decision_telemetry() {
        use maelstrom_w101::combat_turn_evaluator::SpellCardType;

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        capturer.set_scene_frame(1280, 720, true, false, 1.0, 1.0);

        runner.start(0.0);

        let pips = CombatPips::new(4, 1, 0);
        let hand = vec![CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )];
        let player = CombatantState::new(0, "Wizard", MagicSchool::Fire, 450.0);
        let enemies = vec![CombatantState::new(4, "Gobbler", MagicSchool::Ice, 300.0)];

        // Tick 1: enters WaitingForTurn
        let rep1 = runner.tick(
            100.0,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            false,
            true,
        );
        assert!(rep1.visual.in_combat);
        assert_eq!(rep1.engine_state, EngineState::TurnBasedCombat);
        assert!(rep1.combat_phase.is_some());

        // Tick 2 (during stabilization): stays in WaitingForTurn
        let rep2 = runner.tick(
            400.0,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            false,
            true,
        );
        assert_eq!(rep2.combat_phase, Some(CombatSessionPhase::WaitingForTurn));

        // Tick 3 (past 500ms stabilization window): enters TurnReady
        let rep3 = runner.tick(
            700.0,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            false,
            true,
        );
        assert_eq!(rep3.combat_phase, Some(CombatSessionPhase::TurnReady));

        // Tick 4 (in TurnReady): evaluates turn decision and plans card cast actuation
        let rep4 = runner.tick(
            750.0,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            false,
            true,
        );

        assert!(rep4.visual.in_combat);
        assert_eq!(rep4.engine_state, EngineState::TurnBasedCombat);
        assert_eq!(rep4.combat_round, 1);
        assert_eq!(
            rep4.combat_phase,
            Some(CombatSessionPhase::ExecutingActuation)
        );
        assert!(rep4.combat_decision.is_some());
    }

    #[test]
    fn test_platform_runner_quest_chain_topological_routing() {
        use maelstrom_w101::quest_route_synthesizer::lore_of_magic_chain;

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker, capturer);
        runner.start(0.0);

        // 1. Load canonical starter chain into runner
        let chain = lore_of_magic_chain();
        let initial_route = runner
            .load_quest_chain(chain, None, 0.0)
            .expect("Quest chain load should succeed");

        assert_eq!(initial_route.target_anchor_name, "Merle Ambrose");
        assert_eq!(initial_route.destination_zone, "HeadmasterOffice");

        let rep1 = runner.tick(10.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep1.current_zone, "HeadmasterOffice");
        assert_eq!(
            rep1.active_quest
                .as_ref()
                .map(|q| q.target_entity_or_landmark.as_str()),
            Some("Merle Ambrose")
        );
        assert!(rep1.active_route.is_some());
        assert_eq!(rep1.active_route.as_ref().unwrap().waypoints.len(), 1);

        // 2. Simulate NPC dialogue interaction and finish dialogue
        runner
            .engine_mut()
            .dialogue_machine_mut()
            .on_prompt_detected("Press X to Talk");
        let _ = runner
            .engine_mut()
            .dialogue_machine_mut()
            .dispatch_interact();
        let _ = runner.engine_mut().on_dialogue_page(
            "Greetings young wizard! Speak with Bartleby in Ravenwood.",
            true,
            false,
            "The Lore of Magic",
        );
        runner.engine_mut().finish_dialogue();

        // 3. Dialogue completion automatically advanced chain and planned multi-zone route
        let rep2 = runner.tick(20.0, None, &[], None, None, None, None, false, true);
        assert_eq!(
            rep2.active_quest
                .as_ref()
                .map(|q| q.target_entity_or_landmark.as_str()),
            Some("Bartleby")
        );
        let route = rep2
            .active_route
            .as_ref()
            .expect("Route to Bartleby should exist");
        assert_eq!(route.destination_zone, "WizardCity_Ravenwood");
        assert_eq!(
            route.zone_hops,
            vec!["travel_office_to_commons", "travel_commons_to_ravenwood"]
        );
        assert_eq!(route.waypoints.len(), 3);

        // 4. Character transitions through Commons to Ravenwood
        runner.set_current_zone("Ravenwood");
        let rep3 = runner.tick(30.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep3.current_zone, "WizardCity_Ravenwood");

        // 5. Complete Bartleby interaction
        runner.engine_mut().finish_dialogue();
        let rep4 = runner.tick(40.0, None, &[], None, None, None, None, false, true);
        assert_eq!(
            rep4.active_quest
                .as_ref()
                .map(|q| q.target_entity_or_landmark.as_str()),
            Some("Merle Ambrose")
        );
        let return_route = rep4
            .active_route
            .as_ref()
            .expect("Return route should exist");
        assert_eq!(return_route.destination_zone, "HeadmasterOffice");
        assert_eq!(
            return_route.zone_hops,
            vec!["travel_ravenwood_to_commons", "travel_commons_to_office"]
        );

        // 6. Complete Ambrose turn-in dialogue
        runner.engine_mut().finish_dialogue();
        let rep5 = runner.tick(50.0, None, &[], None, None, None, None, false, true);
        assert!(rep5.active_quest.is_none());
        assert!(rep5.active_route.is_none());
    }

    #[test]
    fn test_platform_runner_combat_objective_accounting_and_chain_advancement() {
        use maelstrom_w101::quest_route_synthesizer::unicorn_way_chain;

        let window_tracker = Arc::new(MockWindowTracker::new());
        window_tracker.register_window("WizardGraphicalClient", 0x8008, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x8008));
        let capturer = Arc::new(MockScreenCapturer::new());
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let (mut runner, _actuator) = build_test_runner(window_tracker, capturer.clone());
        runner.start(0.0);
        runner.set_current_zone("Unicorn Way");

        // 1. Load canonical Unicorn Way starter combat chain
        let chain = unicorn_way_chain();
        let _ = runner
            .load_quest_chain(chain, None, 0.0)
            .expect("Unicorn Way chain should load");

        // Step 1: Talk to Private O'Ryan
        runner.engine_mut().finish_dialogue();

        // Step 2: Defeat 3 Lost Souls
        let rep_start = runner.tick(10.0, None, &[], None, None, None, None, false, true);
        assert_eq!(
            rep_start
                .active_quest
                .as_ref()
                .map(|q| q.target_entity_or_landmark.as_str()),
            Some("Lost Souls")
        );
        assert_eq!(rep_start.objective_progress, Some((0, 3)));
        assert!(!rep_start.objective_satisfied);

        // Encounter 1: Combat cycle -> victory
        capturer.set_scene_frame(1280, 720, true, false, 1.0, 1.0);
        let _ = runner.tick(50.0, None, &[], None, None, None, None, false, true);
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep1 = runner.tick(100.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep1.objective_progress, Some((1, 3)));
        assert!(!rep1.objective_satisfied);

        // Encounter 2: Combat cycle -> victory
        capturer.set_scene_frame(1280, 720, true, false, 1.0, 1.0);
        let _ = runner.tick(150.0, None, &[], None, None, None, None, false, true);
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep2 = runner.tick(200.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep2.objective_progress, Some((2, 3)));
        assert!(!rep2.objective_satisfied);

        // Encounter 3: Combat cycle -> 3rd victory fulfills objective and advances chain
        capturer.set_scene_frame(1280, 720, true, false, 1.0, 1.0);
        let _ = runner.tick(250.0, None, &[], None, None, None, None, false, true);
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep3 = runner.tick(300.0, None, &[], None, None, None, None, false, true);

        // Chain automatically advanced to Step 3: Talk to Private Stillson
        assert_eq!(
            rep3.active_quest
                .as_ref()
                .map(|q| q.target_entity_or_landmark.as_str()),
            Some("Private Stillson")
        );
        let route = rep3
            .active_route
            .as_ref()
            .expect("Route to Stillson should be planned");
        assert_eq!(route.target_anchor_name, "Private Stillson");
    }

    #[test]
    fn test_platform_runner_vitals_potion_and_refill_recovery() {
        let tracker = Arc::new(MockWindowTracker::new());
        tracker.register_window("WizardGraphicalClient", 0x8008, (0, 0, 1280, 720));
        tracker.set_foreground(Some(0x8008));
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _) = build_test_runner(tracker, capturer.clone());
        runner.engine_mut().supervisor_mut().start(0.0);
        runner.set_current_zone("The Commons");

        let quest = W101QuestFact::parse_from_text(
            "Enrollment",
            "Talk to Arthur Wethersfield in The Commons",
            true,
            None,
        )
        .expect("Valid quest fact");

        let pose = Pose2D::new(0.0, 0.0, 0.0);
        let _ = runner
            .load_quest_route(&quest, Some(&pose), 0.0)
            .expect("Route loaded");

        assert_eq!(runner.available_potions(), 2);

        // Frame 1: Low health triggers potion consumption
        capturer.set_scene_frame(1280, 720, false, false, 0.15, 1.0);
        let rep1 = runner.tick(50.0, Some(&pose), &[], None, None, None, None, false, true);
        assert_eq!(rep1.engine_state, EngineState::VitalRecoveryGated);
        assert!(rep1.is_vitals_recovering);
        assert_eq!(rep1.available_potions, 1);
        assert_eq!(runner.available_potions(), 1);

        // Frame 2: Vitals restore -> returns to free roam
        capturer.set_scene_frame(1280, 720, false, false, 0.90, 1.0);
        let rep2 = runner.tick(
            1500.0,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );
        assert_eq!(rep2.engine_state, EngineState::FreeRoamNavigation);
        assert!(!rep2.is_vitals_recovering);

        // Frame 3: Potions exhausted -> low health triggers diversion to Commons Potion Vendor
        runner.set_available_potions(0);
        capturer.set_scene_frame(1280, 720, false, false, 0.15, 1.0);
        let rep3 = runner.tick(
            2000.0,
            Some(&pose),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );
        assert_eq!(rep3.engine_state, EngineState::VitalRecoveryGated);
        assert!(rep3.is_vitals_recovering);
        assert_eq!(
            rep3.active_route.as_ref().unwrap().target_anchor_name,
            "Commons Potion Vendor"
        );

        // Frame 4: Arrive at Commons Potion Vendor (120.0, -80.0) -> interact refill
        let vendor_pose = Pose2D::new(120.0, -80.0, 0.0);
        let rep4 = runner.tick(
            3000.0,
            Some(&vendor_pose),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );
        assert_eq!(rep4.engine_state, EngineState::VitalRecoveryGated);
        assert!(rep4.is_vitals_recovering);

        // Frame 5: Vitals restore -> automatic resume of Arthur Wethersfield route
        capturer.set_scene_frame(1280, 720, false, false, 0.90, 1.0);
        let rep5 = runner.tick(
            4000.0,
            Some(&vendor_pose),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );
        assert_eq!(rep5.engine_state, EngineState::FreeRoamNavigation);
        assert!(!rep5.is_vitals_recovering);
        assert_eq!(rep5.available_potions, 2);
        assert_eq!(runner.available_potions(), 2);
        assert_eq!(
            rep5.active_route.as_ref().unwrap().target_anchor_name,
            "Artur Wethersfield"
        );
    }

    #[test]
    fn test_platform_runner_fast_travel_recall_to_commons() {
        let tracker = Arc::new(MockWindowTracker::new());
        tracker.register_window("WizardGraphicalClient", 0x8008, (0, 0, 1280, 720));
        tracker.set_foreground(Some(0x8008));
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _) = build_test_runner(tracker, capturer.clone());
        runner.engine_mut().supervisor_mut().start(0.0);
        runner.set_current_zone("WizardCity_TritonAvenue");

        let quest = W101QuestFact::parse_from_text(
            "Report to Merle",
            "Talk to Merle Ambrose in Headmaster's Office",
            true,
            None,
        )
        .expect("Valid quest fact");

        let pose = Pose2D::new(100.0, 100.0, 0.0);
        let route = runner
            .load_quest_route(&quest, Some(&pose), 0.0)
            .expect("Route planned");
        assert_eq!(route.zone_hops[0], "fast_travel_recall_to_commons");

        // Tick 1: Fast travel actuation dispatches 'C' keypress
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep1 = runner.tick(50.0, Some(&pose), &[], None, None, None, None, false, true);

        assert_eq!(rep1.current_zone, "WizardCity_Commons");
        assert_eq!(
            rep1.active_route.as_ref().unwrap().zone_hops,
            vec!["travel_commons_to_office"]
        );

        // Tick 2: Character marks location in Headmaster's Office
        let ambrose_pose = Pose2D::new(0.0, 50.0, 0.0);
        let _ = runner
            .teleport_gatekeeper_mut()
            .mark_location(
                100.0,
                "WizardCity_HeadmastersOffice",
                ambrose_pose,
                Some("Merle Ambrose".to_string()),
                Some(1.0),
            )
            .expect("Mark placed");

        let rep2 = runner.tick(100.0, Some(&pose), &[], None, None, None, None, false, true);
        assert_eq!(rep2.active_mark_zone.as_deref(), Some("HeadmasterOffice"));
    }

    #[test]
    fn test_platform_runner_deck_profile_switching() {
        let tracker = Arc::new(MockWindowTracker::new());
        tracker.register_window("WizardGraphicalClient", 0x8008, (0, 0, 1280, 720));
        tracker.set_foreground(Some(0x8008));
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _) = build_test_runner(tracker, capturer.clone());
        runner.engine_mut().supervisor_mut().start(0.0);
        assert_eq!(runner.active_deck_profile(), DeckProfileTag::MobAoE);

        // Load boss quest -> auto switches deck profile to BossFeint
        let boss_quest = W101QuestFact::parse_from_text(
            "Golem Challenge",
            "Defeat Golem Tower in Golem Court",
            true,
            None,
        )
        .expect("Valid quest fact");

        let pose = Pose2D::new(0.0, 0.0, 0.0);
        let route = runner.load_quest_route(&boss_quest, Some(&pose), 0.0);
        assert!(route.is_ok());
        assert_eq!(runner.active_deck_profile(), DeckProfileTag::BossFeint);

        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let report1 = runner.tick(50.0, Some(&pose), &[], None, None, None, None, false, true);
        assert_eq!(report1.active_deck_profile, DeckProfileTag::BossFeint);

        // Load mob quest -> auto switches deck profile to MobAoE
        let mob_quest = W101QuestFact::parse_from_text(
            "Lost Souls Patrol",
            "Defeat 3 Lost Souls in Unicorn Way",
            true,
            None,
        )
        .expect("Valid quest fact");

        let route2 = runner.load_quest_route(&mob_quest, Some(&pose), 100.0);
        assert!(route2.is_ok());
        assert_eq!(runner.active_deck_profile(), DeckProfileTag::MobAoE);

        let report2 = runner.tick(150.0, Some(&pose), &[], None, None, None, None, false, true);
        assert_eq!(report2.active_deck_profile, DeckProfileTag::MobAoE);
    }

    #[test]
    fn test_platform_runner_treasure_card_quiver() {
        let tracker = Arc::new(MockWindowTracker::new());
        tracker.register_window("WizardGraphicalClient", 0x8008, (0, 0, 1280, 720));
        tracker.set_foreground(Some(0x8008));
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _) = build_test_runner(tracker, capturer.clone());
        runner.engine_mut().supervisor_mut().start(0.0);

        assert_eq!(runner.sideboard_tc_count(), 11);

        // Tick 1: Healthy free roam navigation has no TC demand
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep1 = runner.tick(50.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep1.sideboard_tc_count, 11);
        assert_eq!(rep1.tc_demand, None);

        // Tick 2: Enter combat with 10% health and only damage cards -> demands EmergencyHeal
        capturer.set_scene_frame(1280, 720, true, false, 0.10, 1.0);
        let pips = CombatPips::new(2, 0, 0);
        let mut player = CombatantState::new(7, "Hero", MagicSchool::Fire, 500.0);
        player.current_health = 50.0;
        let enemies = vec![CombatantState::new(0, "Mob", MagicSchool::Ice, 300.0)];
        let hand = vec![CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0)];

        let rep2 = runner.tick(
            100.0,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            false,
            true,
        );

        assert_eq!(rep2.engine_state, EngineState::TurnBasedCombat);
        assert_eq!(rep2.sideboard_tc_count, 11);
        assert_eq!(rep2.tc_demand, Some(TcCategory::EmergencyHeal));

        // Draw emergency heal TC
        let drawn = runner
            .quiver_mut()
            .draw_card_for_demand(TcCategory::EmergencyHeal, 2);
        assert!(drawn.is_some());
        assert_eq!(runner.sideboard_tc_count(), 10);
    }

    #[test]
    fn test_platform_runner_pet_will_cast_and_cantrip() {
        use maelstrom_w101::pet_and_cantrip_arbiter::{
            CantripChestType, CantripDispatchDecision, PetCombatState,
        };

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        runner.engine_mut().supervisor_mut().start(0.0);

        // Equip starter blade pet
        runner.pet_arbiter_mut().pet_state = PetCombatState::starter_blade_pet(MagicSchool::Fire);

        // Verify initial pet morale and cantrip energy pools
        assert_eq!(runner.pet_morale(), (100, 100));
        assert_eq!(runner.cantrip_energy(), (50, 50));

        // Tick 1: Combat turn with blade pet equipped and damage spell planned -> triggers pet will-cast
        capturer.set_scene_frame(1280, 720, true, false, 0.90, 1.0);
        let pips = CombatPips::new(2, 0, 0);
        let player = CombatantState::new(7, "Hero", MagicSchool::Fire, 500.0);
        let enemies = vec![CombatantState::new(0, "Mob", MagicSchool::Ice, 300.0)];
        let hand = vec![CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0)];

        // Tick 1: Enters combat -> WaitingForTurn
        let _rep1 = runner.tick(
            50.0,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            false,
            true,
        );

        // Tick 2: Past turn stabilization delay (500ms) -> transitions to TurnReady
        let _rep2 = runner.tick(
            600.0,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            false,
            true,
        );

        // Tick 3: Turn ready -> Evaluates hand and triggers Pet Will-Cast (Fire Blade)
        let rep3 = runner.tick(
            650.0,
            None,
            &[],
            Some(&pips),
            Some(&hand),
            Some(&player),
            Some(&enemies),
            false,
            true,
        );

        assert_eq!(rep3.engine_state, EngineState::TurnBasedCombat);
        assert!(rep3.pet_will_cast_active);
        // Morale deducted by 10 (Fire Blade cost)
        assert_eq!(runner.pet_morale(), (90, 100));

        // Cantrip interaction: solo chest within range consumes 5 energy (Magic Touch)
        let chest_decision = runner.pet_arbiter_mut().evaluate_chest_cantrip(
            (100.0, 100.0, 0.0),
            (120.0, 100.0, 0.0),
            &CantripChestType::Solo,
            1,
            150.0,
        );
        assert!(matches!(
            chest_decision,
            CantripDispatchDecision::UnlockChest { .. }
        ));
        assert_eq!(runner.cantrip_energy(), (45, 50));

        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep2 = runner.tick(200.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep2.cantrip_energy, (45, 50));
    }

    #[test]
    fn test_platform_runner_fishing_orchestration() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7007, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x7007));
        runner.engine_mut().supervisor_mut().start(0.0);

        assert_eq!(runner.fishing_phase(), FishingSessionPhase::Inactive);

        // Start fishing
        runner.start_fishing(0.0);
        assert_eq!(runner.fishing_phase(), FishingSessionPhase::SelectingLure);

        // Tick 1 (50ms): Selects lure via hotbar key '1'
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep1 = runner.tick(50.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep1.engine_state, EngineState::AcousticFishing);
        assert_eq!(
            rep1.fishing_phase,
            Some(FishingSessionPhase::AimingAndCasting)
        );

        // Tick 2 (100ms): Dispatches mouse cast into pond
        let rep2 = runner.tick(100.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep2.engine_state, EngineState::AcousticFishing);
        assert_eq!(
            rep2.fishing_phase,
            Some(FishingSessionPhase::WaitingForBobberLand)
        );

        // Stop fishing safely
        let stop_events = runner.stop_fishing();
        assert_eq!(runner.fishing_phase(), FishingSessionPhase::Inactive);
        assert!(stop_events.is_empty());
    }

    #[test]
    fn test_platform_runner_pet_training() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7008, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x7008));
        runner.engine_mut().supervisor_mut().start(0.0);

        assert_eq!(runner.pet_training_phase(), PetTrainingPhase::Inactive);

        // Start pet training with 10 energy
        runner.start_pet_training(10, 0.0);
        assert_eq!(runner.pet_training_phase(), PetTrainingPhase::EnteringKiosk);

        // Tick 1 (50ms): Entering kiosk emits 'X' key press
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep1 = runner.tick(50.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep1.engine_state, EngineState::PetPavilionTraining);
        assert_eq!(
            rep1.pet_training_phase,
            Some(PetTrainingPhase::EnteringKiosk)
        );
        assert_eq!(rep1.pet_pavilion_runs_completed, 0);

        // Stop pet training safely
        let stop_events = runner.stop_pet_training();
        assert_eq!(runner.pet_training_phase(), PetTrainingPhase::Inactive);
        assert!(stop_events.is_empty());
    }

    #[test]
    fn test_platform_runner_silver_chest() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7009, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x7009));
        runner.engine_mut().supervisor_mut().start(0.0);

        assert_eq!(*runner.silver_chest_phase(), SilverChestPhase::Inactive);

        // Start silver chest puzzle solving
        runner
            .start_silver_chest(Some(SilverChestPuzzleType::CatchAKey), 0.0)
            .expect("Start silver chest should succeed");
        assert_eq!(
            *runner.silver_chest_phase(),
            SilverChestPhase::InteractingWithChest
        );

        // Tick 1 (150ms): Emits interact key 'X' (0x58)
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep1 = runner.tick(150.0, None, &[], None, None, None, None, false, true);
        assert_eq!(rep1.engine_state, EngineState::SilverChestPuzzle);
        assert_eq!(
            rep1.silver_chest_phase,
            Some(SilverChestPhase::InteractingWithChest)
        );
        assert_eq!(rep1.silver_chests_opened, 0);

        // Stop silver chest safely
        let stop_events = runner.stop_silver_chest();
        assert_eq!(*runner.silver_chest_phase(), SilverChestPhase::Inactive);
        assert!(stop_events.is_empty());
    }

    #[test]
    fn test_platform_runner_crown_shop_exclusion_and_reagents() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x7010, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x7010));
        runner.engine_mut().supervisor_mut().start(0.0);

        // 1. Reagent collection tick
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let mut visual =
            runner.extract_visual_observation(&capturer.buffer.lock().unwrap(), 1280, 720);
        visual = visual.with_prompt_text("Press X to Collect Frost Flower");

        let rep1 = runner.engine_mut().step(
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
        assert_eq!(runner.total_reagents_harvested(), 1);
        assert!(rep1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));

        // 2. Crown Shop purchase attempt tick: MUST BE HARD BLOCKED and dispatch VK_ESCAPE
        let visual_crowns = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0))
            .with_prompt_text("Buy with Crowns (1250 Crowns)");
        let rep2 = runner.engine_mut().step(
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
        assert!(rep2.crown_purchase_blocked);
        assert_eq!(runner.total_crown_purchases_blocked(), 1);
        assert!(rep2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x1B })); // VK_ESCAPE
        assert!(!rep2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));
    }

    #[test]
    fn test_platform_runner_crafting_lifecycle() {
        use maelstrom_w101::bazaar_and_crafting_orchestrator::starter_novice_ring;

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x8020, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x8020));
        runner.engine_mut().supervisor_mut().start(0.0);

        let ring = starter_novice_ring();
        runner
            .engine_mut()
            .bazaar_crafting_orchestrator_mut()
            .add_reagents("Cat Tail", 2);
        runner
            .engine_mut()
            .bazaar_crafting_orchestrator_mut()
            .add_reagents("Stone Block", 4);

        runner.start_crafting(ring, CraftingStationKind::Basic);

        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep = runner.tick(100.0, None, &[], None, None, None, None, false, true);

        assert_eq!(rep.engine_state, EngineState::BazaarAndCrafting);
        assert_eq!(
            rep.bazaar_crafting_phase,
            Some(BazaarAndCraftingPhase::AtCraftingStation)
        );
        assert_eq!(runner.total_items_crafted(), 1);

        runner.stop_crafting();
    }

    #[test]
    fn test_platform_runner_gardening_lifecycle() {
        use maelstrom_w101::gardening_session_orchestrator::{GardenPlant, PlantGrowthStage};

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x9030, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x9030));
        runner.engine_mut().supervisor_mut().start(0.0);

        let mut elder = GardenPlant::new(50, "Couch Potatoes", (0.0, 0.0, 0.0));
        elder.stage = PlantGrowthStage::Elder;
        runner
            .engine_mut()
            .gardening_orchestrator_mut()
            .upsert_plant(elder);

        runner.start_gardening();

        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep = runner.tick(100.0, None, &[], None, None, None, None, false, true);

        assert_eq!(rep.engine_state, EngineState::GardeningMaintenance);
        assert_eq!(
            rep.gardening_phase,
            Some(GardeningSessionPhase::HarvestingCrops)
        );
        assert_eq!(runner.total_elder_harvests(), 1);

        runner.stop_gardening();
    }

    #[test]
    fn test_platform_runner_housing_plot_lifecycle() {
        use maelstrom_w101::castle_housing_and_plot_engine::{
            seed_couch_potatoes, GardenPlot, PlotSize,
        };

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x9040, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x9040));
        runner.engine_mut().supervisor_mut().start(0.0);

        // Add 1 tilled plot and a pending position
        runner
            .engine_mut()
            .housing_engine_mut()
            .upsert_plot(GardenPlot::new(1, PlotSize::Medium, false, (0.0, 0.0, 0.0)));
        runner
            .engine_mut()
            .housing_engine_mut()
            .add_pending_position((5.0, 5.0, 0.0));

        let cp_spec = seed_couch_potatoes();
        runner.start_housing_plot(Some(cp_spec));

        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep = runner.tick(100.0, None, &[], None, None, None, None, false, true);

        assert_eq!(rep.engine_state, EngineState::CastleHousingPlot);
        assert_eq!(rep.housing_phase, Some(HousingSessionPhase::TillingPlots));
        assert_eq!(runner.total_plots_tilled(), 1);

        runner.stop_housing_plot();
    }

    #[test]
    fn test_platform_runner_castle_magic_lifecycle() {
        use maelstrom_w101::castle_magic_and_estate_orchestrator::TapestryTeleport;

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());

        window_tracker.register_window("WizardGraphicalClient", 0x9050, (100, 100, 1280, 720));
        window_tracker.set_foreground(Some(0x9050));
        runner.engine_mut().supervisor_mut().start(0.0);

        let tapestry = TapestryTeleport::new(
            300,
            "Tapestry to The Commons",
            "The Commons",
            "Wizard City",
            (0.0, 0.0, 0.0),
        );
        runner
            .engine_mut()
            .castle_magic_orchestrator_mut()
            .add_tapestry(tapestry);

        runner.start_castle_magic();
        assert!(runner
            .engine_mut()
            .castle_magic_orchestrator_mut()
            .start_tapestry_teleport(300, 100.0)
            .is_ok());

        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        let rep = runner.tick(100.0, None, &[], None, None, None, None, false, true);

        assert_eq!(rep.engine_state, EngineState::CastleMagicEstate);
        assert_eq!(
            rep.castle_magic_phase,
            Some(CastleMagicPhase::AwaitingEstateZoneTransition)
        );
        assert_eq!(runner.total_tapestry_teleports(), 1);

        runner.stop_castle_magic();
    }

    #[test]
    fn test_runner_probe_panes_only_direction_field_and_episode_scoring_loop() {
        use crate::client_probe::MockClientProcessProbe;

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        window_tracker.register_window("WizardGraphicalClient", 0x9001, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x9001));
        capturer.set_solid_color(1280, 720, 90, 110, 130);

        let probe = Arc::new(MockClientProcessProbe {
            sample: ClientMemorySample {
                process_id: 4242,
                image_hash: "build-live-test".into(),
                module_base: 0x7FF6_1234_0000,
                observed_blocks: vec![("w101.ui_tree_root".into(), 0x7FF6_1234_0000, 0x44, true)],
            },
        });
        let (mut runner, _) = build_test_runner(window_tracker, capturer);
        runner = runner.with_client_probe(probe);
        runner.set_current_zone("TheCommons");
        runner.attach().unwrap();

        // Memory probe automatically ran validation & shift check on attach()
        let bc = runner.last_broadcast();
        assert!(bc.last_memory_report.as_ref().unwrap().build_hash_matched);

        // Plan a single-hop route Commons -> Ravenwood
        runner.route_to("Ravenwood", 10.0).unwrap();
        let pose = Pose2D::new(0.0, 0.0, 0.0);
        let hazard = MobHazard::new(15.0, 10.0, 8.0);
        let _rep1 = runner.tick(
            50.0,
            Some(&pose),
            &[hazard],
            None,
            None,
            None,
            None,
            false,
            true,
        );

        // Zero-copy PanesOnly bundle populated without raw full-frame duplication
        let bundle = runner.last_appropriated_capture().unwrap();
        assert!(bundle.real_buffer.is_none());
        assert!(!bundle.grid_panes.is_empty());

        // DirectionField resolved heading + speed-adaptive Pure Pursuit steering
        assert_eq!(runner.active_speed_profile().len(), 5);
        assert!(runner.last_adaptive_steering().is_some());
        let dir = runner.last_direction().unwrap();
        assert!(dir.rationale.contains("influences="));

        // Transition zone to Ravenwood to close MapRouter training & finish episode
        runner.set_shadow_mode(true);
        runner.set_current_zone("Ravenwood");
        let _rep2 = runner.tick(120.0, Some(&pose), &[], None, None, None, None, false, true);
        let score = runner.score_latest_episode().unwrap();
        assert!(score.receipt_verified);
        assert_eq!(score.goal_completion, 1.0);
        assert!(runner.last_sensor_vote().unwrap().agreed);
        assert!(runner.last_innovation_verdict().unwrap().accepted);
        assert!(runner.flight_recorder().len() >= 2);
        assert!(runner.shadow_report().sample_count >= 1);
        assert!(runner.reflex_skips() >= 1);
    }

    #[test]
    fn test_capture_failure_feeds_unverified_cycles_into_focus_watchdog_safe_halt() {
        use crate::focus_supervisor::{FocusSupervisorConfig, InvertedSafetyPolicy};

        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        window_tracker.register_window("WizardGraphicalClient", 0x9100, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x9100));
        capturer.set_fail_capture(true);

        let focus_cfg = FocusSupervisorConfig {
            focus_lock_enabled: true,
            snap_grace_ms: 500.0,
            user_takeover_threshold_ms: 2_000.0,
            inverted_safety: InvertedSafetyPolicy::ImmediateSafeStop,
            session_budget_ms: None,
            runaway_cycle_threshold: 3,
        };
        let focus_sup = FocusSupervisor::new(0x9100, focus_cfg, 0.0);
        let (mut runner, _actuator) = build_test_runner(window_tracker.clone(), capturer.clone());
        runner = runner.with_focus_supervisor(focus_sup, window_tracker);
        runner.attach().unwrap();
        runner.start(0.0);

        // Even if caller passes verified=true, failed captures must fail closed and trip the
        // FocusSupervisor runaway watchdog on cycle 3.
        let r1 = runner.tick(100.0, None, &[], None, None, None, None, false, true);
        assert!(!r1.capture_ok);
        assert!(!r1.verified);
        assert_ne!(r1.focus_state, Some(FocusState::SafeHalt));

        let r2 = runner.tick(200.0, None, &[], None, None, None, None, false, true);
        assert!(!r2.capture_ok);
        assert!(!r2.verified);
        assert_ne!(r2.focus_state, Some(FocusState::SafeHalt));

        let r3 = runner.tick(300.0, None, &[], None, None, None, None, false, true);
        assert!(!r3.capture_ok);
        assert!(!r3.verified);
        assert_eq!(r3.focus_state, Some(FocusState::SafeHalt));
        assert_eq!(r3.supervisor_state, DispatchState::Stopped);
        assert!(r3.is_clean);
    }

    #[test]
    fn test_route_hop_arrival_measures_pose_error_and_skips_unmeasured_training_samples() {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        window_tracker.register_window("WizardGraphicalClient", 0x9101, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x9101));
        capturer.set_solid_color(1280, 720, 90, 110, 130);

        let (mut runner, _) = build_test_runner(window_tracker, capturer);
        runner.attach().unwrap();
        runner.start(0.0);

        // A. Unmeasured arrival (current_pose=None): must NOT fabricate arrival_error_units=0.0 / succeeded=true.
        runner.set_current_zone("TheCommons");
        let plan = runner.route_to("Ravenwood", 10.0).unwrap();
        assert_eq!(plan.hops.len(), 1);
        let hop = plan.hops[0].clone();
        let _ = runner.tick(50.0, None, &[], None, None, None, None, false, true);
        runner.set_current_zone("Ravenwood");
        let _ = runner.tick(120.0, None, &[], None, None, None, None, false, true);
        assert!(runner.route_training_samples().is_empty());
        assert_eq!(runner.unmeasured_route_hop_arrivals(), 1);

        // B. Measured arrival close to planned hop endpoint -> records real small error & succeeded=true.
        runner.set_current_zone("TheCommons");
        runner.route_to("Ravenwood", 200.0).unwrap();
        let start = Pose2D::new(0.0, 0.0, 0.0);
        let rad = hop.heading_deg.to_radians();
        let near_end = Pose2D::new(
            hop.distance_units * rad.cos() + 1.5,
            hop.distance_units * rad.sin() - 2.0,
            rad,
        );
        let _ = runner.tick(
            220.0,
            Some(&start),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );
        // Advance in small steps within innovation gate max speed so gated_pose accepts near_end.
        let steps = 20;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            let p = Pose2D::new(near_end.x * t, near_end.y * t, rad);
            let _ = runner.tick(
                220.0 + (step as f64) * 500.0,
                Some(&p),
                &[],
                None,
                None,
                None,
                None,
                false,
                true,
            );
        }
        runner.set_current_zone("Ravenwood");
        let _ = runner.tick(
            12_500.0,
            Some(&Pose2D::new(0.0, 0.0, 0.0)),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );
        assert_eq!(runner.route_training_samples().len(), 1);
        let ok_sample = &runner.route_training_samples()[0];
        assert!(ok_sample.succeeded, "{ok_sample:?}");
        assert!(
            (ok_sample.arrival_error_units - 2.5).abs() < 1e-6,
            "expected Euclidean arrival error ~2.5, got {}",
            ok_sample.arrival_error_units
        );

        // C. Measured arrival far from planned hop endpoint -> records real large error & succeeded=false.
        runner.set_current_zone("TheCommons");
        runner.route_to("Ravenwood", 20_000.0).unwrap();
        let _ = runner.tick(
            20_050.0,
            Some(&start),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );
        runner.set_current_zone("Ravenwood");
        let _ = runner.tick(
            20_150.0,
            Some(&start),
            &[],
            None,
            None,
            None,
            None,
            false,
            true,
        );
        assert_eq!(runner.route_training_samples().len(), 2);
        let miss_sample = &runner.route_training_samples()[1];
        assert!(!miss_sample.succeeded, "{miss_sample:?}");
        assert!(
            (miss_sample.arrival_error_units - hop.distance_units.abs()).abs() < 1e-6,
            "expected full hop miss error {}, got {}",
            hop.distance_units.abs(),
            miss_sample.arrival_error_units
        );

        // D. Poses seen only in an unrelated zone are not on this hop's coordinates.
        runner.set_current_zone("TheCommons");
        runner.route_to("Ravenwood", 40_000.0).unwrap();
        for (at, zone) in [(40_050.0, "SomewhereElse"), (40_150.0, "Ravenwood")] {
            runner.set_current_zone(zone);
            let _ = runner.tick(at, Some(&start), &[], None, None, None, None, false, true);
        }
        assert_eq!(runner.route_training_samples().len(), 2);
        assert_eq!(runner.unmeasured_route_hop_arrivals(), 2);
    }
}
