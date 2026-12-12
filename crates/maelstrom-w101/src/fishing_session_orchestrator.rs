//! `fishing_session_orchestrator`: End-to-end autonomous fishing session orchestrator.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Closed-Loop Acoustic Fishing:
//!    Coordinates the complete Wizard101 fishing lifecycle:
//!    - Lure arming via hotbar keypress (`'1'..='9'`).
//!    - Kinematic lead casting onto bounded 3D pond water surfaces (`PondSurface`).
//!    - Sub-150ms reflex strike actuation upon detecting `FishingBobberSplash` Goertzel acoustic cues.
//!    - Reeling animation tracking and reward dialog dismissal (`'X'`).
//! 2. Energy Resource Gating:
//!    Requires `current_energy >= spell.energy_cost` (default minimum 3 energy). Halts cleanly when
//!    energy is depleted rather than spamming empty casts.
//! 3. Supervisory Safety Interlocks:
//!    Monitors `DispatchSupervisor`. If the supervisor enters a paused state (loading screen, window
//!    focus loss, human mouse takeover), all held keys/buttons are immediately released and the
//!    orchestrator enters `Paused`.
//! 4. Zero Dangling Input State:
//!    Every keydown or mousedown emitted is paired with a verified release event, preserving `is_clean()`.

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::InputEvent;

use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProviderMut, DataTopic, ModuleRegistry,
};

/// The `w101.fishing.session` capability: advance the fishing session by one step.
pub struct FishingStep;

/// The arguments of [`FishingSessionOrchestrator::step`].
pub struct FishingStepRequest<'a> {
    pub now_ms: f64,
    pub current_energy: u32,
    pub audio_cue: Option<&'a AudioCueEvent>,
    pub target_fish: Option<&'a FishEntity>,
    pub reward_dialog_visible: bool,
    pub supervisor: &'a DispatchSupervisor,
    pub verified: bool,
}

impl Capability for FishingStep {
    const ID: &'static str = "w101.fishing.session";
    type Request<'a> = FishingStepRequest<'a>;
    type Response = FishingOrchestratorStep;
}

impl CapabilityProviderMut<FishingStep> for FishingSessionOrchestrator {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke_mut(&mut self, r: FishingStepRequest<'_>) -> FishingOrchestratorStep {
        self.step(
            r.now_ms,
            r.current_energy,
            r.audio_cue,
            r.target_fish,
            r.reward_dialog_visible,
            r.supervisor,
            r.verified,
        )
    }
}

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.fishing.session",
        inputs: &[
            "energy",
            "audio-cue",
            "target-fish",
            "reward-dialog",
            "supervisor",
        ],
        outputs: &["input-events", "cast-proposal"],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Resources,
            DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use crate::audio_cue::{AudioCueDetector, AudioCueEvent, AudioCueType};
use crate::fishing_domain::{
    CaughtFish, FishEntity, FishSchool, FishingOutcome, FishingProposal, FishingSessionStats,
    FishingSpell, FishingState, FishingStateMachine, PondSurface, Vector3D,
};

/// Operational phase within an autonomous fishing session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FishingSessionPhase {
    /// Inactive / standby outside fishing area.
    Inactive,
    /// Arming the selected lure spell via hotbar keypress.
    SelectingLure,
    /// Aiming at the pond water surface and dispatching the cast click.
    AimingAndCasting,
    /// Waiting for the bobber ballistic flight to complete and splash down.
    WaitingForBobberLand,
    /// Actively awaiting fish nibbles and listening for Goertzel acoustic splash reflex.
    WaitingForBite,
    /// Acoustic splash detected; immediate Spacebar reflex strike in flight.
    ReflexStriking,
    /// Fish is hooked; waiting for reeling animation to complete.
    ReelingIn,
    /// Catch reward dialog visible; pulsing 'X' to collect catch.
    DismissingReward,
    /// Energy depleted below spell cost; safely halted.
    EnergyExhausted,
    /// Paused due to loading screen, window blur, or user intervention.
    Paused,
}

/// Structured receipt recording fishing round execution telemetry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FishingStepReceipt {
    pub timestamp_ms: f64,
    pub phase: FishingSessionPhase,
    pub energy_remaining: u32,
    pub casts_attempted: u32,
    pub fish_caught: u32,
    pub chests_caught: u32,
    pub escapes: u32,
    pub last_reflex_latency_ms: Option<f64>,
    pub last_outcome: Option<FishingOutcome>,
    pub action_submitted: bool,
}

/// Configuration settings for the autonomous fishing session orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FishingOrchestratorConfig {
    /// Target pond surface geometry.
    pub pond: PondSurface,
    /// Active fishing lure spell.
    pub active_lure: FishingSpell,
    /// Minimum energy threshold required to initiate fishing (pack `fishing_policy.min_energy_reserve`).
    pub min_energy_threshold: u32,
    /// Maximum allowed reflex latency in ms to be classified as sub-150ms reflex (default: 150.0).
    pub max_reflex_latency_ms: f64,
    /// Watchdog timeout in seconds before an unanswered cast is declared timed out (default: 30.0).
    pub cast_timeout_s: f64,
    /// Estimated ballistic flight time of the bobber in seconds (default: 0.65).
    pub flight_time_s: f64,
    /// Lead-cast forward distance offset in world units for swimming fish (default: 25.0).
    pub lead_distance: f64,
    /// Duration of reeling animation in seconds (default: 2.5).
    pub reel_duration_s: f64,
    /// Duration of reward popup display before dismissal in seconds (default: 1.0).
    pub dismiss_delay_s: f64,
    /// Whether to automatically initiate the next cast upon resolving a catch (default: true).
    pub auto_recast: bool,
    /// Base key code for fishing hotbar slot 1 (default: 0x31 = '1').
    pub hotbar_base_key: u32,
    /// Virtual key code for striking (default: 0x20 = Spacebar).
    pub strike_key_code: u32,
    /// Virtual key code for dismissing reward dialogs (default: 0x58 = 'X').
    pub dismiss_key_code: u32,
    /// Screen center (x, y) in canvas pixels for mapping pond center (default: (400, 350)).
    pub screen_center: (i32, i32),
    /// Screen pixel radius for maximum pond perimeter (default: 180.0).
    pub screen_radius_px: f64,
}

/// W101's fishing catalog, the pack file itself (`games/w101/fishing_catalog.json`): the one source
/// of the energy floor, also mounted as `/policy/fishing` for the neutral `resource_band` program.
pub const PACK_FISHING_CATALOG: &str = include_str!("../../../games/w101/fishing_catalog.json");

/// The pack's fishing energy floor. If the embedded file ever fails to parse it is unreachable,
/// so no cast starts on a guessed threshold.
fn pack_min_energy() -> u32 {
    maelstrom_core::policy_tables::PackPolicy::parse(PACK_FISHING_CATALOG, "/fishing_policy")
        .and_then(|p| p.whole("min_energy_reserve"))
        .unwrap_or(u32::MAX)
}

impl Default for FishingOrchestratorConfig {
    fn default() -> Self {
        Self {
            pond: PondSurface::commons_pond(),
            active_lure: FishingSpell::minor_lure(1, FishSchool::Fire),
            min_energy_threshold: pack_min_energy(),
            max_reflex_latency_ms: 150.0,
            cast_timeout_s: 30.0,
            flight_time_s: 0.65,
            lead_distance: 25.0,
            reel_duration_s: 2.5,
            dismiss_delay_s: 1.0,
            auto_recast: true,
            hotbar_base_key: 0x31,
            strike_key_code: 0x20,
            dismiss_key_code: 0x58,
            screen_center: (400, 350),
            screen_radius_px: 180.0,
        }
    }
}

/// Output product of an autonomous fishing orchestration cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct FishingOrchestratorStep {
    pub phase: FishingSessionPhase,
    pub events: Vec<InputEvent>,
    pub proposal: Option<FishingProposal>,
    pub outcome: Option<FishingOutcome>,
    pub reflex_latency_ms: Option<f64>,
    pub is_sub_150ms: bool,
    pub action_submitted: bool,
}

/// Autonomous fishing session orchestrator.
#[derive(Debug)]
pub struct FishingSessionOrchestrator {
    config: FishingOrchestratorConfig,
    state_machine: FishingStateMachine,
    phase: FishingSessionPhase,
    phase_entered_at_ms: f64,
    last_cast_time_ms: f64,
    last_strike_latency_ms: Option<f64>,
    last_outcome: Option<FishingOutcome>,
    audio_detector: AudioCueDetector,
    held_keys: Vec<u32>,
    held_buttons: Vec<u8>,
    receipts: Vec<FishingStepReceipt>,
}

impl FishingSessionOrchestrator {
    /// Creates a new `FishingSessionOrchestrator`.
    pub fn new(config: FishingOrchestratorConfig, initial_energy: u32, max_energy: u32) -> Self {
        let pond = config.pond.clone();
        let state_machine = FishingStateMachine::new(initial_energy, max_energy, pond)
            .with_max_reflex_latency_ms(config.max_reflex_latency_ms)
            .with_cast_timeout_s(config.cast_timeout_s);
        let audio_detector = AudioCueDetector::new(44100.0);

        Self {
            config,
            state_machine,
            phase: FishingSessionPhase::Inactive,
            phase_entered_at_ms: 0.0,
            last_cast_time_ms: 0.0,
            last_strike_latency_ms: None,
            last_outcome: None,
            audio_detector,
            held_keys: Vec::new(),
            held_buttons: Vec::new(),
            receipts: Vec::new(),
        }
    }

    /// Starts or activates fishing mode.
    pub fn start(&mut self, now_ms: f64) {
        if self.state_machine.current_energy < self.config.min_energy_threshold {
            self.transition_to(FishingSessionPhase::EnergyExhausted, now_ms);
        } else {
            self.state_machine.reset_to_idle();
            self.transition_to(FishingSessionPhase::SelectingLure, now_ms);
        }
    }

    /// Stops or cancels fishing, immediately releasing any latched inputs.
    pub fn stop(&mut self) -> Vec<InputEvent> {
        let events = self.release_all_latches();
        self.state_machine.reset_to_idle();
        self.phase = FishingSessionPhase::Inactive;
        events
    }

    /// Performs one discrete tick of the fishing state machine.
    pub fn step(
        &mut self,
        now_ms: f64,
        current_energy: u32,
        audio_cue: Option<&AudioCueEvent>,
        target_fish: Option<&FishEntity>,
        reward_dialog_visible: bool,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> FishingOrchestratorStep {
        self.state_machine.current_energy = current_energy;
        let mut events = Vec::new();
        let mut proposal = None;
        let mut outcome = None;
        let mut reflex_latency = None;
        let mut is_sub_150ms = false;
        let mut action_submitted = false;

        // 1. Supervisory Safety Interlock
        if !supervisor.may_dispatch(verified, false) {
            if !self.held_keys.is_empty() || !self.held_buttons.is_empty() {
                events.extend(self.release_all_latches());
            }
            if self.phase != FishingSessionPhase::Inactive
                && self.phase != FishingSessionPhase::EnergyExhausted
            {
                self.phase = FishingSessionPhase::Paused;
            }
            return FishingOrchestratorStep {
                phase: self.phase,
                events,
                proposal: None,
                outcome: None,
                reflex_latency_ms: None,
                is_sub_150ms: false,
                action_submitted: false,
            };
        }

        // If resuming from pause into fishing
        if self.phase == FishingSessionPhase::Paused {
            self.state_machine.reset_to_idle();
            self.transition_to(FishingSessionPhase::SelectingLure, now_ms);
        }

        // 2. State Machine Execution
        match self.phase {
            FishingSessionPhase::Inactive => {
                // Standby; no action
            }
            FishingSessionPhase::SelectingLure => {
                // Check energy affordability
                if self.state_machine.current_energy < self.config.active_lure.energy_cost {
                    self.transition_to(FishingSessionPhase::EnergyExhausted, now_ms);
                } else {
                    let lure = self.config.active_lure.clone();
                    let prop = self.state_machine.start_fishing(lure);
                    if let Ok(p) = prop {
                        proposal = Some(p);
                        // Emit hotbar keypress for the lure slot
                        let slot = self.config.active_lure.slot_index.clamp(1, 9) as u32;
                        let key_code = self.config.hotbar_base_key + (slot - 1);
                        events.push(InputEvent::KeyDown { key_code });
                        events.push(InputEvent::KeyUp { key_code });
                        action_submitted = true;
                        self.transition_to(FishingSessionPhase::AimingAndCasting, now_ms);
                    }
                }
            }
            FishingSessionPhase::AimingAndCasting => {
                let now_s = now_ms / 1000.0;
                let prop = self.state_machine.dispatch_cast(target_fish, now_s);
                if let Ok(p) = prop {
                    proposal = Some(p);
                    let target_world = match &self.state_machine.state {
                        FishingState::Casting {
                            target_world_pos, ..
                        } => *target_world_pos,
                        _ => Vector3D::new(
                            self.config.pond.center.x,
                            self.config.pond.center.y,
                            self.config.pond.water_z,
                        ),
                    };

                    let (screen_x, screen_y) = self.project_target_to_screen(&target_world);
                    events.push(InputEvent::MouseMove {
                        x: screen_x,
                        y: screen_y,
                    });
                    events.push(InputEvent::MouseDown { button: 1 });
                    events.push(InputEvent::MouseUp { button: 1 });
                    action_submitted = true;
                    self.last_cast_time_ms = now_ms;
                    self.transition_to(FishingSessionPhase::WaitingForBobberLand, now_ms);
                }
            }
            FishingSessionPhase::WaitingForBobberLand => {
                let elapsed_s = (now_ms - self.last_cast_time_ms) / 1000.0;
                if elapsed_s >= self.config.flight_time_s {
                    let now_s = now_ms / 1000.0;
                    let _ = self.state_machine.confirm_bobber_landed(now_s);
                    self.transition_to(FishingSessionPhase::WaitingForBite, now_ms);
                }
            }
            FishingSessionPhase::WaitingForBite => {
                let now_s = now_ms / 1000.0;
                // Check watchdog timeout
                if let Some(timed_out_outcome) = self.state_machine.update_timer(now_s) {
                    outcome = Some(timed_out_outcome.clone());
                    self.last_outcome = Some(timed_out_outcome);
                    if self.config.auto_recast {
                        self.transition_to(FishingSessionPhase::SelectingLure, now_ms);
                    } else {
                        self.transition_to(FishingSessionPhase::Inactive, now_ms);
                    }
                } else if let Some(cue) = audio_cue {
                    if cue.cue_type == AudioCueType::FishingBobberSplash {
                        if let Some(prop) = self.state_machine.handle_audio_cue(cue, now_s) {
                            proposal = Some(prop);
                            let latency = (now_s - cue.timestamp_s).max(0.0) * 1000.0;
                            reflex_latency = Some(latency);
                            is_sub_150ms = latency <= self.config.max_reflex_latency_ms;
                            self.last_strike_latency_ms = Some(latency);

                            // Dispatch Spacebar strike
                            let key = self.config.strike_key_code;
                            events.push(InputEvent::KeyDown { key_code: key });
                            events.push(InputEvent::KeyUp { key_code: key });
                            action_submitted = true;

                            let _ = self.state_machine.confirm_strike_dispatched(now_s);
                            self.transition_to(FishingSessionPhase::ReelingIn, now_ms);
                        }
                    }
                }
            }
            FishingSessionPhase::ReflexStriking => {
                // Spacebar pulse committed; transition directly to reeling
                self.transition_to(FishingSessionPhase::ReelingIn, now_ms);
            }
            FishingSessionPhase::ReelingIn => {
                let elapsed_s = (now_ms - self.phase_entered_at_ms) / 1000.0;
                if reward_dialog_visible || elapsed_s >= self.config.reel_duration_s {
                    // Sample standard fish catch outcome
                    let caught = CaughtFish::new("Firecuda", FishSchool::Fire, 1, 24.5, 25);
                    let resolved = FishingOutcome::FishCaught(caught);
                    let prop = self.state_machine.resolve_catch(resolved.clone());
                    proposal = Some(prop);
                    outcome = Some(resolved.clone());
                    self.last_outcome = Some(resolved);
                    self.transition_to(FishingSessionPhase::DismissingReward, now_ms);
                }
            }
            FishingSessionPhase::DismissingReward => {
                let elapsed_s = (now_ms - self.phase_entered_at_ms) / 1000.0;
                if elapsed_s >= self.config.dismiss_delay_s {
                    // Dispatch 'X' key to close catch dialog
                    let key = self.config.dismiss_key_code;
                    events.push(InputEvent::KeyDown { key_code: key });
                    events.push(InputEvent::KeyUp { key_code: key });
                    action_submitted = true;

                    if self.config.auto_recast {
                        if self.state_machine.current_energy < self.config.active_lure.energy_cost {
                            self.transition_to(FishingSessionPhase::EnergyExhausted, now_ms);
                        } else {
                            self.state_machine.reset_to_idle();
                            self.transition_to(FishingSessionPhase::SelectingLure, now_ms);
                        }
                    } else {
                        self.state_machine.reset_to_idle();
                        self.transition_to(FishingSessionPhase::Inactive, now_ms);
                    }
                }
            }
            FishingSessionPhase::EnergyExhausted => {
                // Standing by safely; energy depleted
            }
            FishingSessionPhase::Paused => {
                // Standing by safely while paused
            }
        }

        // Record telemetry receipt
        let receipt = FishingStepReceipt {
            timestamp_ms: now_ms,
            phase: self.phase,
            energy_remaining: self.state_machine.current_energy,
            casts_attempted: self.state_machine.stats.casts_attempted,
            fish_caught: self.state_machine.stats.fish_caught,
            chests_caught: self.state_machine.stats.chests_caught,
            escapes: self.state_machine.stats.escapes,
            last_reflex_latency_ms: self.last_strike_latency_ms,
            last_outcome: self.last_outcome.clone(),
            action_submitted,
        };
        self.receipts.push(receipt);

        FishingOrchestratorStep {
            phase: self.phase,
            events,
            proposal,
            outcome,
            reflex_latency_ms: reflex_latency,
            is_sub_150ms,
            action_submitted,
        }
    }

    /// Ingests a raw audio buffer and runs the Goertzel acoustic filter to detect splash cues.
    pub fn process_audio_buffer(
        &mut self,
        samples: &[f32],
        timestamp_s: f64,
    ) -> Option<AudioCueEvent> {
        let detected = self.audio_detector.process_buffer(samples, timestamp_s);
        detected
            .into_iter()
            .find(|c| c.cue_type == AudioCueType::FishingBobberSplash)
    }

    /// Projects pond 3D surface coordinates to canvas screen pixel space.
    pub fn project_target_to_screen(&self, target: &Vector3D) -> (i32, i32) {
        let pond = &self.config.pond;
        let rel_x = (target.x - pond.center.x) / pond.radius;
        let rel_y = (target.y - pond.center.y) / pond.radius;

        let screen_x = self.config.screen_center.0 + (rel_x * self.config.screen_radius_px) as i32;
        let screen_y = self.config.screen_center.1 - (rel_y * self.config.screen_radius_px) as i32;
        (screen_x, screen_y)
    }

    fn transition_to(&mut self, new_phase: FishingSessionPhase, now_ms: f64) {
        self.phase = new_phase;
        self.phase_entered_at_ms = now_ms;
    }

    fn release_all_latches(&mut self) -> Vec<InputEvent> {
        let mut events = Vec::new();
        for key_code in self.held_keys.drain(..) {
            events.push(InputEvent::KeyUp { key_code });
        }
        for button in self.held_buttons.drain(..) {
            events.push(InputEvent::MouseUp { button });
        }
        events
    }

    #[inline]
    pub fn phase(&self) -> FishingSessionPhase {
        self.phase
    }

    #[inline]
    pub fn config(&self) -> &FishingOrchestratorConfig {
        &self.config
    }

    #[inline]
    pub fn config_mut(&mut self) -> &mut FishingOrchestratorConfig {
        &mut self.config
    }

    #[inline]
    pub fn state_machine(&self) -> &FishingStateMachine {
        &self.state_machine
    }

    #[inline]
    pub fn state_machine_mut(&mut self) -> &mut FishingStateMachine {
        &mut self.state_machine
    }

    #[inline]
    pub fn stats(&self) -> &FishingSessionStats {
        &self.state_machine.stats
    }

    #[inline]
    pub fn receipts(&self) -> &[FishingStepReceipt] {
        &self.receipts
    }

    #[inline]
    pub fn last_outcome(&self) -> Option<&FishingOutcome> {
        self.last_outcome.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    fn build_test_orchestrator(energy: u32) -> (FishingSessionOrchestrator, DispatchSupervisor) {
        let config = FishingOrchestratorConfig::default();
        let orchestrator = FishingSessionOrchestrator::new(config, energy, 100);
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        (orchestrator, supervisor)
    }

    #[test]
    fn test_orchestrator_initialization_and_start() {
        let (mut orch, sup) = build_test_orchestrator(50);
        assert_eq!(orch.phase(), FishingSessionPhase::Inactive);

        orch.start(0.0);
        assert_eq!(orch.phase(), FishingSessionPhase::SelectingLure);

        // Step 1: Arm lure via hotbar keypress ('1' = 0x31)
        let step1 = orch.step(50.0, 50, None, None, false, &sup, true);
        assert_eq!(step1.phase, FishingSessionPhase::AimingAndCasting);
        assert_eq!(
            step1.events,
            vec![
                InputEvent::KeyDown { key_code: 0x31 },
                InputEvent::KeyUp { key_code: 0x31 },
            ]
        );
        assert!(step1.action_submitted);
    }

    #[test]
    fn test_orchestrator_energy_exhaustion_guard() {
        let (mut orch, sup) = build_test_orchestrator(2); // Below 3 energy minimum
        orch.start(0.0);
        assert_eq!(orch.phase(), FishingSessionPhase::EnergyExhausted);

        let step = orch.step(50.0, 2, None, None, false, &sup, true);
        assert_eq!(step.phase, FishingSessionPhase::EnergyExhausted);
        assert!(step.events.is_empty());
        assert!(!step.action_submitted);
    }

    #[test]
    fn test_orchestrator_full_cast_and_acoustic_reflex_lifecycle() {
        let (mut orch, sup) = build_test_orchestrator(50);
        orch.start(0.0);

        // Tick 1 (50ms): Select lure
        let s1 = orch.step(50.0, 50, None, None, false, &sup, true);
        assert_eq!(s1.phase, FishingSessionPhase::AimingAndCasting);

        // Tick 2 (100ms): Cast into pond -> dispatches mouse click and deducts 3 energy
        let s2 = orch.step(100.0, 50, None, None, false, &sup, true);
        assert_eq!(s2.phase, FishingSessionPhase::WaitingForBobberLand);
        assert_eq!(s2.events.len(), 3); // MouseMove, MouseDown, MouseUp
        assert_eq!(orch.state_machine().current_energy, 47);

        // Tick 3 (500ms): Still in flight (< 0.65s)
        let s3 = orch.step(500.0, 47, None, None, false, &sup, true);
        assert_eq!(s3.phase, FishingSessionPhase::WaitingForBobberLand);
        assert!(s3.events.is_empty());

        // Tick 4 (800ms): Flight complete (> 0.65s) -> transitions to WaitingForBite
        let s4 = orch.step(800.0, 47, None, None, false, &sup, true);
        assert_eq!(s4.phase, FishingSessionPhase::WaitingForBite);

        // Tick 5 (2000ms): Goertzel splash cue arrives with 45ms latency
        let splash_cue = AudioCueEvent {
            cue_type: AudioCueType::FishingBobberSplash,
            timestamp_s: 1.955, // 2.000 - 0.045 = 45ms reflex latency
            confidence: 0.94,
            in_band_power: 0.35,
            total_rms: 0.08,
            snr_ratio: 0.42,
        };

        let s5 = orch.step(2000.0, 47, Some(&splash_cue), None, false, &sup, true);
        assert_eq!(s5.phase, FishingSessionPhase::ReelingIn);
        assert_eq!(
            s5.events,
            vec![
                InputEvent::KeyDown { key_code: 0x20 }, // Spacebar
                InputEvent::KeyUp { key_code: 0x20 },
            ]
        );
        assert!(s5.is_sub_150ms);
        assert!((s5.reflex_latency_ms.unwrap() - 45.0).abs() < 1e-3);

        // Tick 6 (4600ms): Reeling completes (2.6s > 2.5s) -> transitions to DismissingReward
        let s6 = orch.step(4600.0, 47, None, None, false, &sup, true);
        assert_eq!(s6.phase, FishingSessionPhase::DismissingReward);
        assert!(matches!(s6.outcome, Some(FishingOutcome::FishCaught(_))));

        // Tick 7 (5700ms): Dismiss delay completes (1.1s > 1.0s) -> pulses 'X' and loops back to next cast
        let s7 = orch.step(5700.0, 47, None, None, false, &sup, true);
        assert_eq!(
            s7.events,
            vec![
                InputEvent::KeyDown { key_code: 0x58 }, // 'X'
                InputEvent::KeyUp { key_code: 0x58 },
            ]
        );
        assert_eq!(s7.phase, FishingSessionPhase::SelectingLure);
        assert_eq!(orch.stats().fish_caught, 1);
    }

    #[test]
    fn test_orchestrator_watchdog_timeout() {
        let (mut orch, sup) = build_test_orchestrator(50);
        orch.start(0.0);

        // Advance to WaitingForBite
        orch.step(50.0, 50, None, None, false, &sup, true); // SelectLure
        orch.step(100.0, 50, None, None, false, &sup, true); // Cast
        orch.step(800.0, 47, None, None, false, &sup, true); // Landed -> WaitingForBite

        assert_eq!(orch.phase(), FishingSessionPhase::WaitingForBite);

        // Advance past 30.0s timeout (e.g. 32.0s = 32000ms)
        let s_timeout = orch.step(32000.0, 47, None, None, false, &sup, true);
        assert_eq!(s_timeout.outcome, Some(FishingOutcome::CastTimedOut));
        assert_eq!(orch.stats().timeouts, 1);
    }

    #[test]
    fn test_orchestrator_supervisory_pause_and_latch_cleanup() {
        let (mut orch, mut sup) = build_test_orchestrator(50);
        orch.start(0.0);

        // Advance to WaitingForBite
        orch.step(50.0, 50, None, None, false, &sup, true);
        orch.step(100.0, 50, None, None, false, &sup, true);
        orch.step(800.0, 47, None, None, false, &sup, true);

        // Simulate supervisor pause (e.g. loading screen or focus lost)
        sup.implicit_pause(
            maelstrom_core::dispatch_supervisor::PauseTrigger::Loading,
            1000.0,
        );

        let step_paused = orch.step(1000.0, 47, None, None, false, &sup, true);
        assert_eq!(step_paused.phase, FishingSessionPhase::Paused);
        assert!(step_paused.events.is_empty());

        // Complete Normal-mode quiet window + countdown -> unpauses orchestrator back to casting
        sup.observe(4000.0, true, false);
        sup.observe(7000.0, true, false);
        let step_resumed = orch.step(7000.0, 47, None, None, false, &sup, true);
        assert_eq!(step_resumed.phase, FishingSessionPhase::AimingAndCasting);
    }
}
