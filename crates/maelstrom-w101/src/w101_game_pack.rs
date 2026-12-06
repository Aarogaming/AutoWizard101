//! `w101_game_pack`: Wizard101 expressed as a declarative `GamePack` on `maelstrom_core::maelstrom_vm`.
//!
//! All outer wrappers (Enter -> Select -> Kernel -> EarlyExit -> Dismiss, resource budgets,
//! timeouts, cooldowns, safety vetoes, and RAII key latches) live ONCE inside Maelstrom's
//! `ActivityWrapper`. W101 supplies only per-activity button/timing configurations and keymaps.

use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.activity.game-pack",
        inputs: &["perception-context", "activity-config", "supervisor"],
        outputs: &["input-events", "telemetry"],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Resources,
            DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::maelstrom_vm::{
    evaluate_threshold_goal, ActiveKernelControl, ActivityKernelKind, ActivitySpec,
    ActivityWrapper, CooldownPolicyState, CueSequenceKernel, CueStepOutcome, GamePack,
    InterceptDirective, InterceptLaneKernel, LaneEntity, LaneInterceptConfig, MaelstromLease,
    MapEdge, MapRouter, MotionPrimitive, RecoveryMonitor, SharedUiLayout, ThresholdOutcome,
    WrapperAction, WrapperConfig, WrapperCycleOutcome, WrapperCyclePhase, WrapperCycleSignals,
    WrapperPhase, WrapperSignals, WrapperStepResult,
};
use maelstrom_core::viewport_grid::{GridPane3x3, NormalizedPoint};
use maelstrom_core::InputEvent;

use crate::domain_subsystem::{
    DomainSubsystem, PerceptionContext, SubsystemPriority, SubsystemStepResult, SubsystemTelemetry,
};
use crate::pet_pavilion_orchestrator::DanceArrow;

/// Action cues for Fairegrounds `DuelingDiego` (`MG_Dueling_Diego.dll`) mapped to W101 keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiegoCue {
    StrikeHigh, // 'A'
    StrikeMid,  // 'S'
    StrikeLow,  // 'D'
    Jump,       // 'W'
    Block,      // Spacebar
}

impl DiegoCue {
    pub const fn key_code(&self) -> u32 {
        match self {
            DiegoCue::StrikeHigh => 0x41, // 'A'
            DiegoCue::StrikeMid => 0x53,  // 'S'
            DiegoCue::StrikeLow => 0x44,  // 'D'
            DiegoCue::Jump => 0x57,       // 'W'
            DiegoCue::Block => 0x20,      // VK_SPACE
        }
    }
}

/// Declarative Wizard101 `GamePack` manifest registered onto Maelstrom's shared VM.
#[derive(Debug, Clone)]
pub struct W101GamePack {
    activities: Vec<ActivitySpec>,
}

impl Default for W101GamePack {
    fn default() -> Self {
        Self::canonical()
    }
}

impl W101GamePack {
    /// Canonical Wizard101 activity catalog configured purely as `ActivitySpec` + `WrapperConfig`.
    pub fn canonical() -> Self {
        Self {
            activities: vec![
                ActivitySpec::new(
                    "w101.combat_farm",
                    "Turn-Based Combat Farming Loop",
                    ActivityKernelKind::UtilityCardCombat,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 50.0,
                    timeout_ms: None,
                    enter: WrapperAction::None,
                    select: WrapperAction::None,
                    early_exit: WrapperAction::None,
                    dismiss: WrapperAction::TapKey(0x20),
                }),
                ActivitySpec::new(
                    "w101.pet_dance",
                    "Pet Pavilion Dance Game",
                    ActivityKernelKind::CueSequence,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 2,
                    action_interval_ms: 400.0,
                    timeout_ms: None,
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(400, 480),
                    early_exit: WrapperAction::ClickAt(320, 480),
                    dismiss: WrapperAction::ClickAt(320, 480),
                }),
                ActivitySpec::new(
                    "w101.dueling_diego",
                    "Fairegrounds Dueling Diego",
                    ActivityKernelKind::CueSequence,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 140.0,
                    timeout_ms: Some(120_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(400, 450),
                    early_exit: WrapperAction::None,
                    dismiss: WrapperAction::TapKey(0x20),
                }),
                ActivitySpec::new(
                    "w101.gobbler_drop",
                    "Pet Pavilion Gobbler Drop",
                    ActivityKernelKind::InterceptLane,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 2,
                    action_interval_ms: 50.0,
                    timeout_ms: None,
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(400, 480),
                    early_exit: WrapperAction::ClickAt(320, 480),
                    dismiss: WrapperAction::ClickAt(320, 480),
                }),
                ActivitySpec::new(
                    "w101.catch_a_key",
                    "Silver Chest Catch-a-Key",
                    ActivityKernelKind::InterceptLane,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 120.0,
                    timeout_ms: Some(45_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::None,
                    early_exit: WrapperAction::None,
                    dismiss: WrapperAction::TapKey(0x20),
                })
                .with_failure_policy(2, 300_000.0),
                ActivitySpec::new(
                    "w101.shock_a_lock",
                    "Silver Chest Shock-a-Lock",
                    ActivityKernelKind::GridCircuit,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 120.0,
                    timeout_ms: Some(45_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::None,
                    early_exit: WrapperAction::None,
                    dismiss: WrapperAction::TapKey(0x20),
                })
                .with_failure_policy(2, 300_000.0),
                ActivitySpec::new(
                    "w101.lava_lock",
                    "Silver Chest Lava-Lock",
                    ActivityKernelKind::GridCircuit,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 120.0,
                    timeout_ms: Some(45_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::None,
                    early_exit: WrapperAction::None,
                    dismiss: WrapperAction::TapKey(0x20),
                })
                .with_failure_policy(2, 300_000.0),
                ActivitySpec::new(
                    "w101.maze_game",
                    "Pet Pavilion Maze Game",
                    ActivityKernelKind::GridCircuit,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 2,
                    action_interval_ms: 150.0,
                    timeout_ms: None,
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(400, 480),
                    early_exit: WrapperAction::ClickAt(320, 480),
                    dismiss: WrapperAction::ClickAt(320, 480),
                }),
                ActivitySpec::new(
                    "w101.fishing",
                    "Acoustic Splash Fishing",
                    ActivityKernelKind::TimedResourceCycle,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 3,
                    action_interval_ms: 100.0,
                    timeout_ms: Some(30_000.0),
                    enter: WrapperAction::TapKey(0x31),
                    select: WrapperAction::None,
                    early_exit: WrapperAction::None,
                    dismiss: WrapperAction::TapKey(0x58),
                }),
                ActivitySpec::new(
                    "w101.gardening",
                    "Castle Gardening Plot Cycle",
                    ActivityKernelKind::TimedResourceCycle,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 1,
                    action_interval_ms: 150.0,
                    timeout_ms: None,
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::None,
                    early_exit: WrapperAction::None,
                    dismiss: WrapperAction::TapKey(0x58),
                }),
                ActivitySpec::new(
                    "w101.potion_motion",
                    "Fairegrounds Potion Motion",
                    ActivityKernelKind::GridCircuit,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 150.0,
                    timeout_ms: Some(180_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(260, 320),
                    early_exit: WrapperAction::ClickAt(940, 80),
                    dismiss: WrapperAction::ClickAt(500, 800),
                }),
                ActivitySpec::new(
                    "w101.conjuration",
                    "Fairegrounds Conjuration",
                    ActivityKernelKind::GridCircuit,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 150.0,
                    timeout_ms: Some(180_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(380, 320),
                    early_exit: WrapperAction::ClickAt(940, 80),
                    dismiss: WrapperAction::ClickAt(500, 800),
                }),
                ActivitySpec::new(
                    "w101.sorcery_stones",
                    "Fairegrounds Sorcery Stones",
                    ActivityKernelKind::GridCircuit,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 150.0,
                    timeout_ms: Some(180_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(500, 320),
                    early_exit: WrapperAction::ClickAt(940, 80),
                    dismiss: WrapperAction::ClickAt(500, 800),
                }),
                ActivitySpec::new(
                    "w101.skull_riders",
                    "Fairegrounds Skull Riders",
                    ActivityKernelKind::InterceptLane,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 120.0,
                    timeout_ms: Some(180_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(620, 320),
                    early_exit: WrapperAction::ClickAt(940, 80),
                    dismiss: WrapperAction::ClickAt(500, 800),
                }),
                ActivitySpec::new(
                    "w101.doodle_doug",
                    "Fairegrounds Doodle Doug",
                    ActivityKernelKind::GridCircuit,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 140.0,
                    timeout_ms: Some(180_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(260, 440),
                    early_exit: WrapperAction::ClickAt(940, 80),
                    dismiss: WrapperAction::ClickAt(500, 800),
                }),
                ActivitySpec::new(
                    "w101.choo_choo_zoo",
                    "Fairegrounds Choo-Choo Zoo",
                    ActivityKernelKind::GridCircuit,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 140.0,
                    timeout_ms: Some(180_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(380, 440),
                    early_exit: WrapperAction::ClickAt(940, 80),
                    dismiss: WrapperAction::ClickAt(500, 800),
                }),
                ActivitySpec::new(
                    "w101.hot_shots",
                    "Fairegrounds Hot Shots",
                    ActivityKernelKind::InterceptLane,
                )
                .with_wrapper(WrapperConfig {
                    min_resource_cost: 0,
                    action_interval_ms: 120.0,
                    timeout_ms: Some(180_000.0),
                    enter: WrapperAction::TapKey(0x58),
                    select: WrapperAction::ClickAt(500, 440),
                    early_exit: WrapperAction::ClickAt(940, 80),
                    dismiss: WrapperAction::ClickAt(500, 800),
                }),
            ],
        }
    }

    /// Returns the shared normalized intro/play/exit/rewards layout reused by an activity.
    /// Mini-games differ only by their selector tile coordinate inside the shared page template.
    pub fn shared_layout_for(activity_id: &str) -> SharedUiLayout {
        match activity_id {
            "w101.potion_motion" => {
                SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.26, 0.32))
            }
            "w101.conjuration" => {
                SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.38, 0.32))
            }
            "w101.sorcery_stones" => {
                SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.50, 0.32))
            }
            "w101.skull_riders" => {
                SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.62, 0.32))
            }
            "w101.doodle_doug" => {
                SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.26, 0.44))
            }
            "w101.choo_choo_zoo" => {
                SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.38, 0.44))
            }
            "w101.hot_shots" => {
                SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.50, 0.44))
            }
            "w101.dueling_diego" => {
                SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.62, 0.44))
            }
            "w101.pet_dance" => {
                SharedUiLayout::w101_pet_pavilion(NormalizedPoint::new_clamped(0.35, 0.48))
            }
            "w101.gobbler_drop" => {
                SharedUiLayout::w101_pet_pavilion(NormalizedPoint::new_clamped(0.50, 0.48))
            }
            "w101.maze_game" => {
                SharedUiLayout::w101_pet_pavilion(NormalizedPoint::new_clamped(0.65, 0.48))
            }
            _ => SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.40, 0.48)),
        }
    }

    /// Declares only the `GridPane3x3` screen slices needed for a given activity.
    pub fn capture_panes_for(activity_id: &str) -> Vec<GridPane3x3> {
        match activity_id {
            "w101.combat_farm" => vec![
                GridPane3x3::Center,
                GridPane3x3::BottomLeft,
                GridPane3x3::BottomCenter,
                GridPane3x3::BottomRight,
            ],
            "w101.fishing" => vec![GridPane3x3::Center, GridPane3x3::BottomLeft],
            _ => vec![
                GridPane3x3::TopCenter,
                GridPane3x3::Center,
                GridPane3x3::BottomCenter,
            ],
        }
    }

    /// Seeded Wizard City "Google Maps" router (`Here -> Destination X`) over composable motion primitives.
    pub fn default_map_router() -> MapRouter {
        let mut router = MapRouter::new();
        router.register_alias("commons", "TheCommons");
        router.register_alias("the commons", "TheCommons");
        router.register_alias("wizardcity_commons", "TheCommons");
        router.register_alias("wizardcity_thecommons", "TheCommons");
        router.register_alias("wizardcity_ravenwood", "Ravenwood");
        router.register_alias("fairegrounds", "Fairegrounds");
        router.register_alias("fairgrounds", "Fairegrounds");
        router.register_alias("wizardcity_fairgrounds", "Fairegrounds");
        router.register_alias("wizardcity_fairegrounds", "Fairegrounds");
        router.register_alias("pet pavilion", "PetPavilion");
        router.register_alias("pet games", "PetPavilion");
        router.register_alias("wizardcity_petpavilion", "PetPavilion");
        router.register_alias("bazaar", "OldeTown.Bazaar");
        router.register_alias("oldetown", "OldeTown");
        router.register_alias("wizardcity_oldetown", "OldeTown");
        router.register_alias("unicorn way", "UnicornWay");
        router.register_alias("wizardcity_unicornway", "UnicornWay");

        let mut add_bi = |a: &str, b: &str, ms: f64, deg: f64, dist: f64, prompt: Option<&str>| {
            let prim_ab = match prompt {
                Some(p) => MotionPrimitive::InteractPortal {
                    prompt: p.to_string(),
                },
                None => MotionPrimitive::WalkForward {
                    heading_deg: deg,
                    duration_ms: ms,
                },
            };
            let rev_deg = (deg + 180.0) % 360.0;
            let prim_ba = match prompt {
                Some(p) => MotionPrimitive::InteractPortal {
                    prompt: p.to_string(),
                },
                None => MotionPrimitive::WalkForward {
                    heading_deg: rev_deg,
                    duration_ms: ms,
                },
            };
            router.add_edge(MapEdge {
                from: a.to_string(),
                to: b.to_string(),
                base_cost_ms: ms,
                heading_deg: deg,
                distance_units: dist,
                primitive: prim_ab,
            });
            router.add_edge(MapEdge {
                from: b.to_string(),
                to: a.to_string(),
                base_cost_ms: ms,
                heading_deg: rev_deg,
                distance_units: dist,
                primitive: prim_ba,
            });
        };

        add_bi(
            "TheCommons",
            "Ravenwood",
            4500.0,
            0.0,
            140.0,
            Some("Enter Ravenwood"),
        );
        add_bi(
            "TheCommons",
            "PetPavilion",
            5200.0,
            90.0,
            160.0,
            Some("Enter Pet Pavilion"),
        );
        add_bi("TheCommons", "Fairegrounds", 3800.0, 315.0, 110.0, None);
        add_bi(
            "TheCommons",
            "UnicornWay",
            4200.0,
            225.0,
            130.0,
            Some("Enter Unicorn Way"),
        );
        add_bi(
            "TheCommons",
            "OldeTown",
            4800.0,
            45.0,
            150.0,
            Some("Enter Olde Town"),
        );
        add_bi(
            "OldeTown",
            "OldeTown.Bazaar",
            2600.0,
            90.0,
            80.0,
            Some("Enter Bazaar"),
        );
        router
    }
}

impl GamePack for W101GamePack {
    fn pack_id(&self) -> &'static str {
        "wizard101"
    }

    fn activities(&self) -> &[ActivitySpec] {
        &self.activities
    }
}

/// Externalizable W101 activity catalog and Wizard City map router (`games/w101/activity_catalog.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct W101ActivityCatalogPack {
    pub schema_version: u32,
    pub workspace_id: alloc::string::String,
    pub activities: Vec<ActivitySpec>,
    pub map_router: MapRouter,
}

impl W101ActivityCatalogPack {
    /// Builds the canonical W101 activity + map router catalog from `W101GamePack`.
    pub fn w101_default() -> Self {
        Self {
            schema_version: 1,
            workspace_id: alloc::string::String::from("w101"),
            activities: W101GamePack::canonical().activities,
            map_router: W101GamePack::default_map_router(),
        }
    }
}

/// Active mode executed by `W101PackRunner` inside Maelstrom's shared `ActivityWrapper`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum W101PackMode {
    Idle,
    CueActivity {
        activity_id: &'static str,
        target_score: u32,
    },
    InterceptActivity {
        activity_id: &'static str,
        target_score: u32,
    },
}

/// Unified, configuration-driven W101 runner backed by ONE shared `ActivityWrapper`,
/// an always-active `RecoveryMonitor`, and the shared `Sigil -> Select -> Play -> GamePart -> Rewards -> RepeatOrReturnToIdle` cycle.
#[derive(Debug)]
pub struct W101PackRunner {
    pack: W101GamePack,
    mode: W101PackMode,
    wrapper: ActivityWrapper,
    cue_kernel: CueSequenceKernel,
    lane_kernel: InterceptLaneKernel,
    progress_score: u32,
    recovery: RecoveryMonitor,
    cycle_phase: WrapperCyclePhase,
    cycle_layout: SharedUiLayout,
    target_rounds: u32,
    rounds_done: u32,
}

impl Default for W101PackRunner {
    fn default() -> Self {
        Self::new(W101GamePack::canonical())
    }
}

impl W101PackRunner {
    pub fn new(pack: W101GamePack) -> Self {
        Self {
            pack,
            mode: W101PackMode::Idle,
            wrapper: ActivityWrapper::new(
                WrapperConfig::default(),
                CooldownPolicyState::new(3, 300_000.0),
            ),
            cue_kernel: CueSequenceKernel::new(140.0),
            lane_kernel: InterceptLaneKernel::new(LaneInterceptConfig::default()),
            progress_score: 0,
            recovery: RecoveryMonitor::default(),
            cycle_phase: WrapperCyclePhase::Idle,
            cycle_layout: W101GamePack::shared_layout_for("w101.pet_dance"),
            target_rounds: 1,
            rounds_done: 0,
        }
    }

    pub fn pack(&self) -> &W101GamePack {
        &self.pack
    }

    pub fn mode(&self) -> &W101PackMode {
        &self.mode
    }

    pub fn wrapper(&self) -> &ActivityWrapper {
        &self.wrapper
    }

    pub fn recovery(&self) -> &RecoveryMonitor {
        &self.recovery
    }

    pub fn cycle_phase(&self) -> WrapperCyclePhase {
        self.cycle_phase
    }

    pub fn rounds_done(&self) -> u32 {
        self.rounds_done
    }

    pub fn completed_runs(&self) -> u32 {
        self.wrapper.runs_completed
    }

    /// Starts the canonical `Sigil -> Select -> Play -> GamePart -> Rewards -> RepeatOrReturnToIdle`
    /// cycle for ANY W101 mini-game/activity using shared normalized button layouts and active recovery.
    pub fn begin_cycle_activity(
        &mut self,
        activity_id: &'static str,
        target_score: u32,
        target_rounds: u32,
        now_ms: f64,
        available_resource: u32,
    ) -> Result<(), &'static str> {
        self.begin_wrapped_activity(activity_id, target_score, now_ms, available_resource)?;
        self.cycle_layout = W101GamePack::shared_layout_for(activity_id);
        self.target_rounds = target_rounds.max(1);
        self.rounds_done = 0;
        self.recovery.arm_run(now_ms);
        self.cycle_phase = WrapperCyclePhase::Sigil;
        Ok(())
    }

    /// Steps the canonical `Sigil -> Select -> Play -> GamePart -> Rewards -> RepeatOrReturnToIdle` cycle.
    pub fn step_cycle(
        &mut self,
        signals: &WrapperCycleSignals<'_>,
        current_score: u32,
        entities: &[LaneEntity],
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> WrapperCycleOutcome {
        let cue = &mut self.cue_kernel;
        let lane = &mut self.lane_kernel;
        let mode = &mut self.mode;
        let prog = &mut self.progress_score;
        let layout = &self.cycle_layout;
        let target_rounds = self.target_rounds;

        let out = self.wrapper.step_cycle_with(
            signals,
            layout,
            target_rounds,
            &mut self.rounds_done,
            &mut self.cycle_phase,
            &mut self.recovery,
            supervisor,
            verified,
            |permit, latches, events| match *mode {
                W101PackMode::Idle => ActiveKernelControl::Completed,
                W101PackMode::CueActivity { target_score, .. } => {
                    match cue.step(permit, signals.now_ms, events) {
                        CueStepOutcome::Dispatched {
                            sequence_completed: true,
                            ..
                        } => {
                            *prog += 1;
                            if matches!(
                                evaluate_threshold_goal(*prog, target_score),
                                ThresholdOutcome::Reached { .. }
                            ) {
                                ActiveKernelControl::ExitEarly
                            } else {
                                ActiveKernelControl::Continue { submitted: true }
                            }
                        }
                        CueStepOutcome::Dispatched { .. } => {
                            ActiveKernelControl::Continue { submitted: true }
                        }
                        CueStepOutcome::WaitingInterval | CueStepOutcome::EmptyQueue => {
                            ActiveKernelControl::Continue { submitted: false }
                        }
                    }
                }
                W101PackMode::InterceptActivity { target_score, .. } => {
                    *prog = current_score;
                    if matches!(
                        evaluate_threshold_goal(current_score, target_score),
                        ThresholdOutcome::Reached { .. }
                    ) {
                        ActiveKernelControl::ExitEarly
                    } else {
                        let (_, changed) = lane.step(permit, entities, latches, events);
                        ActiveKernelControl::Continue { submitted: changed }
                    }
                }
            },
        );
        if out.cycle_phase == WrapperCyclePhase::Completed {
            self.mode = W101PackMode::Idle;
        }
        out
    }

    /// Prevents panic-stops while non-idle: releases all held keys/mouse latches and
    /// routes through `RecoveryMonitor::request_safe_stop` -> `ReturningToIdle`.
    pub fn stop_safe(&mut self, reason: &str) -> Vec<InputEvent> {
        let mut events = Vec::new();
        self.cue_kernel.clear();
        self.recovery
            .request_safe_stop(reason, &mut self.wrapper.latches, &mut events);
        if self.cycle_phase != WrapperCyclePhase::Idle {
            self.cycle_phase = WrapperCyclePhase::ReturningToIdle;
        }
        self.mode = W101PackMode::Idle;
        events
    }

    /// Configures `ActivityWrapper` directly from a declarative pack entry and enters `Active`.
    fn configure_wrapper_for(&mut self, spec: &ActivitySpec, immediate_active: bool) {
        self.wrapper.config = spec.wrapper.clone();
        self.wrapper.cooldown =
            CooldownPolicyState::new(spec.max_consecutive_failures, spec.cooldown_ms);
        self.wrapper.phase = if immediate_active {
            WrapperPhase::Active
        } else {
            WrapperPhase::Idle
        };
    }

    /// Starts any cue-based W101 mini-game (`w101.pet_dance`, `w101.dueling_diego`) via shared wrapper.
    pub fn start_cue_activity(
        &mut self,
        activity_id: &'static str,
        target_score: u32,
    ) -> Result<(), &'static str> {
        let spec = self
            .pack
            .find_activity(activity_id)
            .ok_or("Unknown W101 cue activity")?
            .clone();
        self.configure_wrapper_for(&spec, true);
        self.cue_kernel = CueSequenceKernel::new(spec.wrapper.action_interval_ms);
        self.progress_score = 0;
        self.mode = W101PackMode::CueActivity {
            activity_id,
            target_score,
        };
        Ok(())
    }

    /// Starts any lateral-intercept W101 mini-game (`w101.catch_a_key`, `w101.gobbler_drop`).
    pub fn start_intercept_activity(
        &mut self,
        activity_id: &'static str,
        target_score: u32,
        left_vk: u32,
        right_vk: u32,
    ) -> Result<(), &'static str> {
        let spec = self
            .pack
            .find_activity(activity_id)
            .ok_or("Unknown W101 intercept activity")?
            .clone();
        self.configure_wrapper_for(&spec, true);
        let mut cfg = LaneInterceptConfig::default();
        cfg.left_vk = left_vk;
        cfg.right_vk = right_vk;
        self.lane_kernel = InterceptLaneKernel::new(cfg);
        self.progress_score = 0;
        self.mode = W101PackMode::InterceptActivity {
            activity_id,
            target_score,
        };
        Ok(())
    }

    /// Starts the complete Enter -> Select -> Active -> Exit -> Dismiss lifecycle for any activity in `W101GamePack`.
    pub fn begin_wrapped_activity(
        &mut self,
        activity_id: &'static str,
        target_score: u32,
        now_ms: f64,
        available_resource: u32,
    ) -> Result<(), &'static str> {
        let spec = self
            .pack
            .find_activity(activity_id)
            .ok_or("Unknown W101 activity")?
            .clone();
        self.configure_wrapper_for(&spec, false);
        self.progress_score = 0;
        self.wrapper.start(now_ms, available_resource)?;
        match spec.kernel {
            ActivityKernelKind::CueSequence => {
                self.cue_kernel = CueSequenceKernel::new(spec.wrapper.action_interval_ms);
                self.mode = W101PackMode::CueActivity {
                    activity_id,
                    target_score,
                };
            }
            ActivityKernelKind::InterceptLane => {
                let mut cfg = LaneInterceptConfig::default();
                if activity_id == "w101.gobbler_drop" {
                    cfg.left_vk = 0x25;
                    cfg.right_vk = 0x27;
                }
                self.lane_kernel = InterceptLaneKernel::new(cfg);
                self.mode = W101PackMode::InterceptActivity {
                    activity_id,
                    target_score,
                };
            }
            _ => {}
        }
        Ok(())
    }

    pub fn load_dance_arrows(&mut self, arrows: &[DanceArrow]) {
        self.cue_kernel
            .load(arrows.iter().map(|a| a.key_code()).collect());
    }

    pub fn load_diego_cues(&mut self, cues: &[DiegoCue]) {
        self.cue_kernel
            .load(cues.iter().map(|c| c.key_code()).collect());
    }

    /// Executes the full unified wrapper + active kernel step (`Enter -> Select -> Kernel -> Exit -> Dismiss`).
    pub fn step_wrapped(
        &mut self,
        signals: &WrapperSignals<'_>,
        current_score: u32,
        entities: &[LaneEntity],
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> WrapperStepResult {
        let cue = &mut self.cue_kernel;
        let lane = &mut self.lane_kernel;
        let mode = &mut self.mode;
        let prog = &mut self.progress_score;

        let res =
            self.wrapper
                .step_with(
                    signals,
                    supervisor,
                    verified,
                    |permit, latches, events| match *mode {
                        W101PackMode::Idle => ActiveKernelControl::Completed,
                        W101PackMode::CueActivity { target_score, .. } => {
                            match cue.step(permit, signals.now_ms, events) {
                                CueStepOutcome::Dispatched {
                                    sequence_completed: true,
                                    ..
                                } => {
                                    *prog += 1;
                                    if matches!(
                                        evaluate_threshold_goal(*prog, target_score),
                                        ThresholdOutcome::Reached { .. }
                                    ) {
                                        ActiveKernelControl::ExitEarly
                                    } else {
                                        ActiveKernelControl::Continue { submitted: true }
                                    }
                                }
                                CueStepOutcome::Dispatched { .. } => {
                                    ActiveKernelControl::Continue { submitted: true }
                                }
                                CueStepOutcome::WaitingInterval | CueStepOutcome::EmptyQueue => {
                                    ActiveKernelControl::Continue { submitted: false }
                                }
                            }
                        }
                        W101PackMode::InterceptActivity { target_score, .. } => {
                            *prog = current_score;
                            if matches!(
                                evaluate_threshold_goal(current_score, target_score),
                                ThresholdOutcome::Reached { .. }
                            ) {
                                ActiveKernelControl::ExitEarly
                            } else {
                                let (_, changed) = lane.step(permit, entities, latches, events);
                                ActiveKernelControl::Continue { submitted: changed }
                            }
                        }
                    },
                );

        if matches!(
            res.phase,
            WrapperPhase::Completed | WrapperPhase::Failed | WrapperPhase::CooldownLocked { .. }
        ) {
            self.mode = W101PackMode::Idle;
        }
        res
    }

    /// Direct kernel cue step (active-phase helper).
    pub fn step_cue(
        &mut self,
        now_ms: f64,
        prompt_text: Option<&str>,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> (Vec<InputEvent>, Option<CueStepOutcome>, bool) {
        let mut events = Vec::new();
        let Ok(permit) = MaelstromLease::acquire(
            supervisor,
            verified,
            false,
            Some(&mut self.wrapper.safety_veto),
            prompt_text,
            &mut self.wrapper.latches,
            &mut events,
        ) else {
            return (events, None, false);
        };

        let out = self.cue_kernel.step(&permit, now_ms, &mut events);
        let mut completed_goal = false;
        if let CueStepOutcome::Dispatched {
            sequence_completed: true,
            ..
        } = out
        {
            self.progress_score += 1;
            if let W101PackMode::CueActivity { target_score, .. } = self.mode {
                if matches!(
                    evaluate_threshold_goal(self.progress_score, target_score),
                    ThresholdOutcome::Reached { .. }
                ) {
                    self.wrapper.runs_completed += 1;
                    self.wrapper.phase = WrapperPhase::Idle;
                    self.mode = W101PackMode::Idle;
                    completed_goal = true;
                }
            }
        }
        (events, Some(out), completed_goal)
    }

    /// Direct kernel lane-intercept step (active-phase helper).
    pub fn step_intercept(
        &mut self,
        current_score: u32,
        entities: &[LaneEntity],
        prompt_text: Option<&str>,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> (Vec<InputEvent>, Option<InterceptDirective>, bool) {
        let mut events = Vec::new();
        let Ok(permit) = MaelstromLease::acquire(
            supervisor,
            verified,
            false,
            Some(&mut self.wrapper.safety_veto),
            prompt_text,
            &mut self.wrapper.latches,
            &mut events,
        ) else {
            return (events, None, false);
        };

        self.progress_score = current_score;
        if let W101PackMode::InterceptActivity { target_score, .. } = self.mode {
            if matches!(
                evaluate_threshold_goal(current_score, target_score),
                ThresholdOutcome::Reached { .. }
            ) {
                self.wrapper.latches.release_all(&mut events);
                self.wrapper.runs_completed += 1;
                self.wrapper.phase = WrapperPhase::Idle;
                self.mode = W101PackMode::Idle;
                return (events, Some(InterceptDirective::Hold), true);
            }
        }

        let (dir, _) =
            self.lane_kernel
                .step(&permit, entities, &mut self.wrapper.latches, &mut events);
        (events, Some(dir), false)
    }
}

impl DomainSubsystem for W101PackRunner {
    fn name(&self) -> &'static str {
        "w101_game_pack"
    }

    fn evaluate_priority(&self, _ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if self.mode == W101PackMode::Idle {
            SubsystemPriority::Disabled
        } else {
            SubsystemPriority::ActiveSession
        }
    }

    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let events = match self.mode {
            W101PackMode::Idle => Vec::new(),
            W101PackMode::CueActivity { .. } => {
                self.step_cue(ctx.now_ms, ctx.prompt_text, supervisor, ctx.verified)
                    .0
            }
            W101PackMode::InterceptActivity { .. } => {
                self.step_intercept(
                    self.progress_score,
                    &[],
                    ctx.prompt_text,
                    supervisor,
                    ctx.verified,
                )
                .0
            }
        };
        SubsystemStepResult {
            events,
            consumed_tick: self.mode != W101PackMode::Idle,
            telemetry: self.telemetry(),
        }
    }

    fn stop(&mut self) -> Vec<InputEvent> {
        self.cue_kernel.clear();
        self.mode = W101PackMode::Idle;
        self.wrapper.stop()
    }

    fn telemetry(&self) -> SubsystemTelemetry {
        let phase_label = match self.mode {
            W101PackMode::Idle => "Idle",
            W101PackMode::CueActivity { .. } => "CueActivity",
            W101PackMode::InterceptActivity { .. } => "InterceptActivity",
        };
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label,
            actions_completed: self.wrapper.runs_completed,
            is_active: self.mode != W101PackMode::Idle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;
    use maelstrom_core::maelstrom_vm::RecoveryPhase;

    #[test]
    fn test_w101_game_pack_expresses_diego_dance_gobbler_and_chest_on_shared_kernels() {
        let pack = W101GamePack::canonical();
        assert_eq!(pack.pack_id(), "wizard101");
        assert!(pack.find_activity("w101.dueling_diego").is_some());
        assert!(pack.find_activity("w101.pet_dance").is_some());
        assert!(pack.find_activity("w101.catch_a_key").is_some());
        assert!(pack.find_activity("w101.combat_farm").is_some());

        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        let mut runner = W101PackRunner::new(pack);

        // 1. Dueling Diego via CueSequenceKernel
        runner.start_cue_activity("w101.dueling_diego", 1).unwrap();
        runner.load_diego_cues(&[DiegoCue::StrikeHigh, DiegoCue::Block]);
        let (ev1, o1, done1) = runner.step_cue(200.0, None, &sup, true);
        assert!(!done1);
        assert_eq!(
            o1,
            Some(CueStepOutcome::Dispatched {
                key_code: 0x41,
                index: 0,
                sequence_completed: false
            })
        );
        assert_eq!(
            ev1,
            vec![
                InputEvent::KeyDown { key_code: 0x41 },
                InputEvent::KeyUp { key_code: 0x41 }
            ]
        );

        let (ev2, _, done2) = runner.step_cue(400.0, None, &sup, true);
        assert!(done2);
        assert_eq!(
            ev2,
            vec![
                InputEvent::KeyDown { key_code: 0x20 },
                InputEvent::KeyUp { key_code: 0x20 }
            ]
        );
        assert_eq!(runner.completed_runs(), 1);

        // 2. Gobbler Drop via same InterceptLaneKernel configured with Arrow keys (0x25, 0x27)
        runner
            .start_intercept_activity("w101.gobbler_drop", 100, 0x25, 0x27)
            .unwrap();
        let (ev3, dir3, done3) = runner.step_intercept(
            20,
            &[LaneEntity {
                x: 0.9,
                y: 0.8,
                is_hazard: false,
                priority: 1.0,
            }],
            None,
            &sup,
            true,
        );
        assert!(!done3);
        assert_eq!(dir3, Some(InterceptDirective::MovePositive));
        assert!(ev3.contains(&InputEvent::KeyDown { key_code: 0x27 }));

        let (ev4, dir4, done4) = runner.step_intercept(100, &[], None, &sup, true);
        assert!(done4);
        assert_eq!(dir4, Some(InterceptDirective::Hold));
        assert!(ev4.contains(&InputEvent::KeyUp { key_code: 0x27 }));
        assert_eq!(runner.completed_runs(), 2);
    }

    #[test]
    fn test_w101_unified_wrapper_drives_pet_dance_end_to_end_from_config() {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        let mut runner = W101PackRunner::default();

        // Enter -> Select -> Play CueSequence -> EarlyExit -> Dismiss using ONLY W101GamePack config
        runner
            .begin_wrapped_activity("w101.pet_dance", 1, 0.0, 20)
            .unwrap();
        assert_eq!(runner.wrapper().phase, WrapperPhase::Entering);

        let s_enter = runner.step_wrapped(
            &WrapperSignals {
                now_ms: 400.0,
                available_resource: 20,
                menu_visible: false,
                active_visible: false,
                summary_visible: false,
                prompt_text: None,
            },
            0,
            &[],
            &sup,
            true,
        );
        assert!(s_enter
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));

        let _ = runner.step_wrapped(
            &WrapperSignals {
                now_ms: 500.0,
                available_resource: 20,
                menu_visible: true,
                active_visible: false,
                summary_visible: false,
                prompt_text: None,
            },
            0,
            &[],
            &sup,
            true,
        );
        let s_sel = runner.step_wrapped(
            &WrapperSignals {
                now_ms: 900.0,
                available_resource: 20,
                menu_visible: true,
                active_visible: false,
                summary_visible: false,
                prompt_text: None,
            },
            0,
            &[],
            &sup,
            true,
        );
        assert!(s_sel
            .events
            .contains(&InputEvent::MouseMove { x: 400, y: 480 }));

        runner.load_dance_arrows(&[DanceArrow::Up]);
        let s_play = runner.step_wrapped(
            &WrapperSignals {
                now_ms: 1400.0,
                available_resource: 18,
                menu_visible: false,
                active_visible: true,
                summary_visible: false,
                prompt_text: None,
            },
            0,
            &[],
            &sup,
            true,
        );
        assert_eq!(s_play.phase, WrapperPhase::Exiting);
        assert!(s_play
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x26 }));
    }

    #[test]
    fn test_w101_pack_runner_shared_cycle_safe_stop_and_google_maps_router() {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        let mut runner = W101PackRunner::default();
        assert!(runner.pack().find_activity("w101.potion_motion").is_some());
        assert!(runner.pack().find_activity("w101.conjuration").is_some());

        runner
            .begin_cycle_activity("w101.potion_motion", 1000, 1, 0.0, 0)
            .unwrap();
        assert!(runner.recovery().is_active());
        assert_eq!(runner.cycle_phase(), WrapperCyclePhase::Sigil);

        // Non-idle safe stop never panic-stops; transitions to ReturningToIdle
        let _ev = runner.stop_safe("user-requested-safe-stop");
        assert_eq!(runner.cycle_phase(), WrapperCyclePhase::ReturningToIdle);
        assert_eq!(runner.recovery().phase, RecoveryPhase::DrainingNonIdle);

        // Google-Maps router from current zone to "fairgrounds" or "bazaar"
        let router = W101GamePack::default_map_router();
        let route = router.route("Ravenwood", "bazaar").unwrap();
        assert_eq!(route.destination, "OldeTown.Bazaar");
        assert!(route.hops.len() >= 3);
    }
}
