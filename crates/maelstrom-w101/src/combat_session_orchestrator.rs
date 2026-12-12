//! `combat_session_orchestrator`: Lifecycle state machine and single-use turn execution controller.
//!
//! Bridges high-level tactical turn evaluation (`CombatTurnEvaluator`) with low-level
//! resolution-invariant cursor kinematics (`CombatActuator` / `TrajectoryStreamer`).
//!
//! Enforces critical runtime invariants:
//! 1. Single-use turn commitment (exactly one card cast or pass per combat round).
//! 2. Emergency flee triggers when health drops below critical thresholds.
//! 3. Turn stabilization delays preventing premature actuation during card dealing animations.
//! 4. Fail-safe cancellation and button releases if dispatch permissions are lost.

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::kinematics::{FastPrng, Point2D};
use maelstrom_core::normalized_interaction::NormalizedInteractionScaler;
use maelstrom_core::trajectory_streamer::{StreamStep, TrajectoryStreamer};
use maelstrom_core::InputEvent;

use maelstrom_core::data_service::{
    CallError, CallSpec, Capability, CapabilityProviderMut, DataTopic, MasterRegistry,
    ModuleRegistry,
};

/// The `w101.combat.turn-execution` capability: advance one duel by one step.
pub struct TurnExecute;

/// The arguments of [`CombatSessionOrchestrator::step`].
pub struct TurnExecutionRequest<'a> {
    pub now_ms: f64,
    pub in_combat_visual: bool,
    pub health_ratio: Option<f64>,
    pub pips: Option<&'a CombatPips>,
    pub hand: Option<&'a [CombatCardCandidate]>,
    pub player: Option<&'a CombatantState>,
    pub enemies: Option<&'a [CombatantState]>,
    pub supervisor: &'a DispatchSupervisor,
    pub is_verified: bool,
}

impl Capability for TurnExecute {
    const ID: &'static str = "w101.combat.turn-execution";
    type Request<'a> = TurnExecutionRequest<'a>;
    type Response = CombatOrchestratorStep;
}

impl CapabilityProviderMut<TurnExecute> for CombatSessionOrchestrator {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke_mut(&mut self, r: TurnExecutionRequest<'_>) -> CombatOrchestratorStep {
        self.step(
            r.now_ms,
            r.in_combat_visual,
            r.health_ratio,
            r.pips,
            r.hand,
            r.player,
            r.enemies,
            r.supervisor,
            r.is_verified,
        )
    }
}

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.combat.turn-execution",
        inputs: &[
            "combat-visual",
            "health",
            "pips",
            "hand",
            "combatants",
            "supervisor",
        ],
        outputs: &["input-events"],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Resources,
            DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &["w101.combat.turn-evaluate"],
};

use crate::combat_turn_evaluator::{
    CombatCardCandidate, CombatDecision, CombatPips, CombatTurnEvaluator, CombatantState,
    TurnEvaluate, TurnRequest,
};
use crate::normalized_combat_layout::CombatActuator;

/// Lifecycle phase within a combat encounter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatSessionPhase {
    /// Outside duel circle / free-roam navigation.
    Inactive,
    /// Duel circle joined; waiting for card deal and UI to stabilize.
    WaitingForTurn,
    /// Hand cards and pips stabilized; ready to evaluate tactical decision.
    TurnReady,
    /// Actuation streamer in progress (card drag or pass/flee click).
    ExecutingActuation,
    /// Turn action submitted; waiting for spell animations and damage resolution.
    TurnCommitted,
    /// Emergency flee executed.
    Fled,
}

/// Persistent record of an executed combat round action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundActionReceipt {
    pub round: u32,
    pub timestamp_ms: f64,
    pub decision: CombatDecision,
    pub completed: bool,
}

/// Configuration parameters for the combat session orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatOrchestratorConfig {
    /// Emergency flee health threshold (0.0 to 1.0; pack `combat_policy.flee_health_ratio`). Set to
    /// 0.0 to disable auto-flee.
    pub flee_health_threshold: f64,
    /// Delay in milliseconds before evaluating hand after combat UI appears (default: 500ms).
    pub turn_stabilization_ms: f64,
    /// Default screen position `(x, y)` for cursor before passing turn.
    pub default_cursor_pos: (f64, f64),
}

/// The pack's flee floor. If the embedded policy ever fails to parse it is 1.0: every turn below
/// full health flees, so no fight continues on a guessed floor.
fn pack_flee_health_ratio() -> f64 {
    maelstrom_core::policy_tables::PackPolicy::parse(
        crate::combat_turn_evaluator::PACK_COMBAT_POLICY,
        "/combat_policy",
    )
    .and_then(|p| p.number("flee_health_ratio"))
    .unwrap_or(1.0)
}

impl Default for CombatOrchestratorConfig {
    fn default() -> Self {
        Self {
            flee_health_threshold: pack_flee_health_ratio(),
            turn_stabilization_ms: 500.0,
            default_cursor_pos: (400.0, 300.0),
        }
    }
}

/// Output product of a combat orchestration step.
#[derive(Debug, Clone, PartialEq)]
pub struct CombatOrchestratorStep {
    pub phase: CombatSessionPhase,
    pub round: u32,
    pub events: Vec<InputEvent>,
    pub active_decision: Option<CombatDecision>,
    pub action_submitted: bool,
}

/// Autonomous combat session orchestrator.
#[derive(Debug)]
pub struct CombatSessionOrchestrator {
    config: CombatOrchestratorConfig,
    evaluator: CombatTurnEvaluator,
    scaler: NormalizedInteractionScaler,
    phase: CombatSessionPhase,
    current_round: u32,
    phase_entered_at_ms: f64,
    last_decision: Option<CombatDecision>,
    active_streamer: Option<TrajectoryStreamer>,
    rng: FastPrng,
    receipts: Vec<RoundActionReceipt>,
    /// Registry that must name `evaluator`'s module as the turn provider before it is asked.
    capabilities: MasterRegistry,
    refused_call: Option<CallError>,
}

impl CombatSessionOrchestrator {
    /// Creates a new `CombatSessionOrchestrator`.
    pub fn new(
        config: CombatOrchestratorConfig,
        evaluator: CombatTurnEvaluator,
        scaler: NormalizedInteractionScaler,
        seed: u64,
    ) -> Self {
        Self {
            capabilities: crate::module_registries::registry(),
            refused_call: None,
            config,
            evaluator,
            scaler,
            phase: CombatSessionPhase::Inactive,
            current_round: 0,
            phase_entered_at_ms: 0.0,
            last_decision: None,
            active_streamer: None,
            rng: FastPrng::new(seed),
            receipts: Vec::new(),
        }
    }

    /// Replaces the registry the turn decision is called through.
    pub fn with_capabilities(mut self, capabilities: MasterRegistry) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// [`Self::with_capabilities`] for a session already running.
    pub fn set_capabilities(&mut self, capabilities: MasterRegistry) {
        self.capabilities = capabilities;
    }

    /// Why the latest turn decision was not made, if the registry refused the call.
    pub fn refused_call(&self) -> Option<CallError> {
        self.refused_call
    }

    /// Abandons the duel in progress and returns the release for any button still held.
    pub fn abort(&mut self) -> Vec<InputEvent> {
        let events = self
            .active_streamer
            .take()
            .map(|mut streamer| streamer.cancel())
            .unwrap_or_default();
        self.phase = CombatSessionPhase::Inactive;
        self.current_round = 0;
        self.last_decision = None;
        events
    }

    /// Advances the combat session state machine by clock time `now_ms`.
    pub fn step(
        &mut self,
        now_ms: f64,
        in_combat_visual: bool,
        health_ratio: Option<f64>,
        pips: Option<&CombatPips>,
        hand: Option<&[CombatCardCandidate]>,
        player: Option<&CombatantState>,
        enemies: Option<&[CombatantState]>,
        supervisor: &DispatchSupervisor,
        is_verified: bool,
    ) -> CombatOrchestratorStep {
        let mut events = Vec::new();
        let mut action_submitted = false;

        // 1. Encounter exit or entry transitions
        if !in_combat_visual {
            if self.phase != CombatSessionPhase::Inactive {
                self.transition_to(CombatSessionPhase::Inactive, now_ms);
                self.current_round = 0;
                self.active_streamer = None;
                self.last_decision = None;
            }
            return CombatOrchestratorStep {
                phase: self.phase,
                round: self.current_round,
                events,
                active_decision: None,
                action_submitted: false,
            };
        }

        if self.phase == CombatSessionPhase::Inactive {
            self.current_round = 1;
            self.transition_to(CombatSessionPhase::WaitingForTurn, now_ms);
        }

        let default_pos = Point2D::new(
            self.config.default_cursor_pos.0,
            self.config.default_cursor_pos.1,
        );

        // 2. Emergency flee evaluation (if enabled and health drops below critical threshold)
        if self.config.flee_health_threshold > 0.0
            && matches!(
                self.phase,
                CombatSessionPhase::WaitingForTurn | CombatSessionPhase::TurnReady
            )
        {
            if let Some(ratio) = health_ratio {
                if ratio <= self.config.flee_health_threshold {
                    if let Ok(streamer) = CombatActuator::plan_flee(
                        &self.scaler,
                        default_pos,
                        &mut self.rng,
                    )
                    .map(|plan| {
                        TrajectoryStreamer::new(
                            plan,
                            maelstrom_core::trajectory_streamer::MotionIntent::Click { button: 1 },
                        )
                    }) {
                        self.active_streamer = Some(streamer);
                        self.last_decision = Some(CombatDecision::Pass {
                            reason: String::from("emergency-flee"),
                        });
                        self.transition_to(CombatSessionPhase::ExecutingActuation, now_ms);
                    }
                }
            }
        }

        // 3. State machine lifecycle processing
        match self.phase {
            CombatSessionPhase::WaitingForTurn => {
                let elapsed = now_ms - self.phase_entered_at_ms;
                if elapsed >= self.config.turn_stabilization_ms {
                    self.transition_to(CombatSessionPhase::TurnReady, now_ms);
                }
            }
            CombatSessionPhase::TurnReady => {
                if let (Some(cur_pips), Some(cur_hand), Some(cur_player), Some(cur_enemies)) =
                    (pips, hand, player, enemies)
                {
                    if !cur_hand.is_empty() && !cur_enemies.is_empty() {
                        let called = self.capabilities.call::<TurnEvaluate, _>(
                            &self.evaluator,
                            TurnRequest {
                                pips: cur_pips,
                                hand: cur_hand,
                                player: cur_player,
                                enemies: cur_enemies,
                            },
                        );
                        self.refused_call = called.as_ref().err().copied();
                        let Ok(decision) = called else {
                            // Nothing is cast or passed without a registered provider.
                            return CombatOrchestratorStep {
                                phase: self.phase,
                                round: self.current_round,
                                events,
                                active_decision: None,
                                action_submitted,
                            };
                        };

                        let streamer_res = match &decision {
                            CombatDecision::PlayCard {
                                slot_index,
                                total_cards,
                                target_index,
                                ..
                            } => CombatActuator::create_cast_streamer(
                                &self.scaler,
                                *slot_index,
                                *total_cards,
                                *target_index,
                                &mut self.rng,
                            ),
                            CombatDecision::Pass { .. } => CombatActuator::create_pass_streamer(
                                &self.scaler,
                                default_pos,
                                &mut self.rng,
                            ),
                        };

                        if let Ok(streamer) = streamer_res {
                            self.active_streamer = Some(streamer);
                            self.last_decision = Some(decision);
                            self.transition_to(CombatSessionPhase::ExecutingActuation, now_ms);
                        }
                    }
                }
            }
            CombatSessionPhase::ExecutingActuation => {
                if let Some(mut streamer) = self.active_streamer.take() {
                    let step = streamer.step(now_ms, supervisor, is_verified, false);
                    match step {
                        StreamStep::Events(stream_events) => {
                            events.extend(stream_events);
                            self.active_streamer = Some(streamer);
                        }
                        StreamStep::Completed { .. } => {
                            action_submitted = true;
                            if let Some(decision) = self.last_decision.clone() {
                                self.receipts.push(RoundActionReceipt {
                                    round: self.current_round,
                                    timestamp_ms: now_ms,
                                    decision,
                                    completed: true,
                                });
                            }
                            if self.last_decision
                                == Some(CombatDecision::Pass {
                                    reason: "emergency-flee".into(),
                                })
                            {
                                self.transition_to(CombatSessionPhase::Fled, now_ms);
                            } else {
                                self.transition_to(CombatSessionPhase::TurnCommitted, now_ms);
                            }
                        }
                        StreamStep::Paused { .. } => {
                            self.active_streamer = Some(streamer);
                        }
                        StreamStep::Cancelled => {
                            if let Some(decision) = self.last_decision.clone() {
                                self.receipts.push(RoundActionReceipt {
                                    round: self.current_round,
                                    timestamp_ms: now_ms,
                                    decision,
                                    completed: false,
                                });
                            }
                            self.transition_to(CombatSessionPhase::TurnCommitted, now_ms);
                        }
                    }
                }
            }
            CombatSessionPhase::TurnCommitted => {
                // Single-use commitment active: no actions are permitted until the next round starts
            }
            CombatSessionPhase::Inactive | CombatSessionPhase::Fled => {}
        }

        CombatOrchestratorStep {
            phase: self.phase,
            round: self.current_round,
            events,
            active_decision: self.last_decision.clone(),
            action_submitted,
        }
    }

    /// Explicitly notifies the orchestrator that a new round has commenced.
    /// Resets the single-use action latch and transitions to `WaitingForTurn`.
    pub fn notify_next_round(&mut self, next_round: u32, now_ms: f64) {
        if self.phase == CombatSessionPhase::TurnCommitted {
            self.current_round = next_round;
            self.active_streamer = None;
            self.last_decision = None;
            self.transition_to(CombatSessionPhase::WaitingForTurn, now_ms);
        }
    }

    /// Triggers an immediate manual flee command.
    pub fn trigger_manual_flee(
        &mut self,
        now_ms: f64,
        current_pos: Option<Point2D>,
    ) -> Result<(), &'static str> {
        let cur = current_pos.unwrap_or_else(|| {
            Point2D::new(
                self.config.default_cursor_pos.0,
                self.config.default_cursor_pos.1,
            )
        });
        let plan = CombatActuator::plan_flee(&self.scaler, cur, &mut self.rng)
            .map_err(|_| "Failed to plan flee motion")?;

        self.active_streamer = Some(TrajectoryStreamer::new(
            plan,
            maelstrom_core::trajectory_streamer::MotionIntent::Click { button: 1 },
        ));
        self.last_decision = Some(CombatDecision::Pass {
            reason: String::from("manual-flee"),
        });
        self.transition_to(CombatSessionPhase::ExecutingActuation, now_ms);
        Ok(())
    }

    #[inline]
    fn transition_to(&mut self, new_phase: CombatSessionPhase, now_ms: f64) {
        self.phase = new_phase;
        self.phase_entered_at_ms = now_ms;
    }

    #[inline]
    pub fn config(&self) -> &CombatOrchestratorConfig {
        &self.config
    }

    #[inline]
    pub fn phase(&self) -> CombatSessionPhase {
        self.phase
    }

    #[inline]
    pub fn current_round(&self) -> u32 {
        self.current_round
    }

    #[inline]
    pub fn receipts(&self) -> &[RoundActionReceipt] {
        &self.receipts
    }

    #[inline]
    pub fn evaluator(&self) -> &CombatTurnEvaluator {
        &self.evaluator
    }

    #[inline]
    pub fn evaluator_mut(&mut self) -> &mut CombatTurnEvaluator {
        &mut self.evaluator
    }

    #[inline]
    pub fn scaler(&self) -> &NormalizedInteractionScaler {
        &self.scaler
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_turn_evaluator::{MagicSchool, SpellCardType};
    use crate::domain_subsystem::{DomainSubsystem, PerceptionContext};
    use maelstrom_core::dispatch_supervisor::OperatingMode;
    use maelstrom_core::normalized_interaction::InteractionViewport;

    fn setup_test_orchestrator() -> (CombatSessionOrchestrator, DispatchSupervisor) {
        let config = CombatOrchestratorConfig {
            flee_health_threshold: 0.20,
            turn_stabilization_ms: 200.0,
            default_cursor_pos: (400.0, 300.0),
        };
        let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 1.2);
        let viewport = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(viewport);
        let orchestrator = CombatSessionOrchestrator::new(config, evaluator, scaler, 42);

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        (orchestrator, supervisor)
    }

    fn sample_cards() -> Vec<CombatCardCandidate> {
        vec![
            CombatCardCandidate::new(
                0,
                "Firecat",
                MagicSchool::Fire,
                1,
                SpellCardType::DamageSingle,
            )
            .with_damage(100.0),
            CombatCardCandidate::new(
                1,
                "Fire Elf",
                MagicSchool::Fire,
                2,
                SpellCardType::DamageOverTime,
            )
            .with_damage(260.0),
        ]
    }

    fn sample_player() -> CombatantState {
        CombatantState::new(0, "Hero", MagicSchool::Fire, 500.0)
    }

    fn sample_enemies() -> Vec<CombatantState> {
        vec![CombatantState::new(
            0,
            "Gobbler Scout",
            MagicSchool::Ice,
            150.0,
        )]
    }

    #[test]
    fn test_initialization_and_inactive_state() {
        let (orchestrator, _supervisor) = setup_test_orchestrator();
        assert_eq!(orchestrator.phase(), CombatSessionPhase::Inactive);
        assert_eq!(orchestrator.current_round(), 0);
        assert!(orchestrator.receipts().is_empty());
    }

    #[test]
    fn domain_subsystem_forwards_qualified_combat_facts_to_evaluator() {
        let (mut orchestrator, supervisor) = setup_test_orchestrator();
        let cards = sample_cards();
        let player = sample_player();
        let enemies = sample_enemies();
        let pips = CombatPips::new(2, 0, 0);
        let mut ctx = PerceptionContext {
            now_ms: 0.0,
            player_pose: None,
            prompt_text: None,
            in_combat: true,
            is_loading: false,
            health_ratio: Some(1.0),
            mana_ratio: None,
            current_energy: 0,
            combat_pips: None,
            combat_hand: None,
            combat_player: None,
            combat_enemies: None,
            verified: true,
        };

        DomainSubsystem::step(&mut orchestrator, &ctx, &supervisor);
        ctx.now_ms = 250.0;
        DomainSubsystem::step(&mut orchestrator, &ctx, &supervisor);
        assert_eq!(orchestrator.phase(), CombatSessionPhase::TurnReady);

        ctx.now_ms = 260.0;
        ctx.combat_pips = Some(&pips);
        ctx.combat_hand = Some(&cards);
        ctx.combat_player = Some(&player);
        ctx.combat_enemies = Some(&enemies);
        let stepped = DomainSubsystem::step(&mut orchestrator, &ctx, &supervisor);
        assert_eq!(orchestrator.phase(), CombatSessionPhase::ExecutingActuation);
        assert!(stepped.consumed_tick);
    }

    #[test]
    fn test_enter_combat_and_stabilization_to_turn_ready() {
        let (mut orchestrator, supervisor) = setup_test_orchestrator();

        // Step 1: Detect combat visual -> transitions to WaitingForTurn (round 1)
        let step1 = orchestrator.step(
            0.0,
            true,
            Some(1.0),
            None,
            None,
            None,
            None,
            &supervisor,
            true,
        );
        assert_eq!(step1.phase, CombatSessionPhase::WaitingForTurn);
        assert_eq!(step1.round, 1);

        // Step 2: Elapsed time 100ms < 200ms -> still WaitingForTurn
        let step2 = orchestrator.step(
            100.0,
            true,
            Some(1.0),
            None,
            None,
            None,
            None,
            &supervisor,
            true,
        );
        assert_eq!(step2.phase, CombatSessionPhase::WaitingForTurn);

        // Step 3: Elapsed time 250ms >= 200ms -> transitions to TurnReady
        let step3 = orchestrator.step(
            250.0,
            true,
            Some(1.0),
            None,
            None,
            None,
            None,
            &supervisor,
            true,
        );
        assert_eq!(step3.phase, CombatSessionPhase::TurnReady);
    }

    #[test]
    fn test_evaluation_to_actuation_and_single_use_commitment() {
        let (mut orchestrator, supervisor) = setup_test_orchestrator();
        let cards = sample_cards();
        let player = sample_player();
        let enemies = sample_enemies();
        let pips = CombatPips::new(2, 0, 0);

        // Advance to TurnReady
        let _ = orchestrator.step(
            0.0,
            true,
            Some(1.0),
            None,
            None,
            None,
            None,
            &supervisor,
            true,
        );
        let _ = orchestrator.step(
            250.0,
            true,
            Some(1.0),
            None,
            None,
            None,
            None,
            &supervisor,
            true,
        );
        assert_eq!(orchestrator.phase(), CombatSessionPhase::TurnReady);

        // Provide cards & pips -> Evaluator decides to cast Firecat and starts actuation
        let step_eval = orchestrator.step(
            260.0,
            true,
            Some(1.0),
            Some(&pips),
            Some(&cards),
            Some(&player),
            Some(&enemies),
            &supervisor,
            true,
        );
        assert_eq!(step_eval.phase, CombatSessionPhase::ExecutingActuation);
        assert!(step_eval.active_decision.is_some());

        // Fast-forward actuation steps until completion
        let mut finished = false;
        let mut now = 300.0;
        for _ in 0..100 {
            now += 50.0;
            let step = orchestrator.step(
                now,
                true,
                Some(1.0),
                Some(&pips),
                Some(&cards),
                Some(&player),
                Some(&enemies),
                &supervisor,
                true,
            );
            if step.action_submitted {
                finished = true;
                assert_eq!(step.phase, CombatSessionPhase::TurnCommitted);
                break;
            }
        }
        assert!(finished, "Actuation should complete");
        assert_eq!(orchestrator.phase(), CombatSessionPhase::TurnCommitted);
        assert_eq!(orchestrator.receipts().len(), 1);
        assert!(orchestrator.receipts()[0].completed);

        // Next step in same round: single-use commitment ensures NO new events are emitted!
        let step_committed = orchestrator.step(
            now + 100.0,
            true,
            Some(1.0),
            Some(&pips),
            Some(&cards),
            Some(&player),
            Some(&enemies),
            &supervisor,
            true,
        );
        assert!(step_committed.events.is_empty());
        assert!(!step_committed.action_submitted);

        // Notify next round (round 2)
        orchestrator.notify_next_round(2, now + 200.0);
        assert_eq!(orchestrator.phase(), CombatSessionPhase::WaitingForTurn);
        assert_eq!(orchestrator.current_round(), 2);
    }

    #[test]
    fn test_emergency_flee_triggered_on_low_health() {
        let (mut orchestrator, supervisor) = setup_test_orchestrator();

        // Advance to WaitingForTurn
        let _ = orchestrator.step(
            0.0,
            true,
            Some(1.0),
            None,
            None,
            None,
            None,
            &supervisor,
            true,
        );

        // Health drops to 10% (below 20% threshold)
        let step_flee = orchestrator.step(
            50.0,
            true,
            Some(0.10),
            None,
            None,
            None,
            None,
            &supervisor,
            true,
        );
        assert_eq!(step_flee.phase, CombatSessionPhase::ExecutingActuation);
        assert!(matches!(
            step_flee.active_decision,
            Some(CombatDecision::Pass { reason }) if reason == "emergency-flee"
        ));
    }

    #[test]
    fn test_manual_flee_command() {
        let (mut orchestrator, _supervisor) = setup_test_orchestrator();
        let res = orchestrator.trigger_manual_flee(100.0, None);
        assert!(res.is_ok());
        assert_eq!(orchestrator.phase(), CombatSessionPhase::ExecutingActuation);
    }

    #[test]
    fn turn_is_decided_only_while_the_evaluator_is_the_registered_provider() {
        let player = CombatantState::new(4, "Wizard", MagicSchool::Fire, 500.0);
        let enemy = CombatantState::new(0, "Mob", MagicSchool::Ice, 100.0);
        let card =
            CombatCardCandidate::new(0, "Pixie", MagicSchool::Life, 2, SpellCardType::HealSelf);
        let pips = CombatPips::new(2, 0, 0);
        let mut withdrawn = MasterRegistry::default();
        withdrawn
            .register(&[&crate::combat_turn_evaluator::REGISTRY])
            .expect("register");
        assert!(withdrawn.unregister(crate::combat_turn_evaluator::REGISTRY.module));
        for (registry, expected) in [
            (None, None),
            (
                Some(withdrawn),
                Some(CallError::Unprovided("w101.combat.turn-evaluate")),
            ),
        ] {
            let (mut session, supervisor) = setup_test_orchestrator();
            if let Some(registry) = registry {
                session = session.with_capabilities(registry);
            }
            for now_ms in [0.0, 500.0, 600.0] {
                session.step(
                    now_ms,
                    true,
                    Some(1.0),
                    Some(&pips),
                    Some(core::slice::from_ref(&card)),
                    Some(&player),
                    Some(core::slice::from_ref(&enemy)),
                    &supervisor,
                    true,
                );
            }
            assert_eq!(session.refused_call(), expected);
            if expected.is_some() {
                assert_eq!(session.phase(), CombatSessionPhase::TurnReady);
                assert!(session.receipts().is_empty());
            } else {
                assert_ne!(session.phase(), CombatSessionPhase::TurnReady);
            }
        }
    }
}
