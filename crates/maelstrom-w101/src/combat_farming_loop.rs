//! `combat_farming_loop`: End-to-end Wizard101 combat farming orchestrator.
//!
//! Unifies the complete outer & inner farming cycle:
//! 1. Engagement (`ApproachingTarget` -> `SoftPathTo` / sigil `InteractPrimitive`)
//! 2. In-Duel Execution (`InDuelCombat` -> pre-enchant pairing + `CombatSessionOrchestrator`)
//! 3. Post-Battle Vitals & Fountain Recovery (`PostCombatRecovery` via `VitalsRecoveryManager`)
//! 4. Loop Budget & Telemetry (settled battle exits, enchant proposals and recovery).

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.combat.farming-loop",
        inputs: &[
            "pose",
            "combat-state",
            "vitals",
            "prompt-text",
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
    calls: &["w101.combat.turn-execution"],
};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::primitives::{
    InteractFilter, InteractPhase, InteractPrimitive, PathTarget, SoftPathTo,
};
use maelstrom_core::safety_veto::{SafetyVetoFilter, SafetyVetoOutcome};
use maelstrom_core::steering::Pose2D;
use maelstrom_core::InputEvent;

use crate::combat_session_orchestrator::{
    CombatOrchestratorStep, CombatSessionOrchestrator, TurnExecute, TurnExecutionRequest,
};
use crate::combat_turn_evaluator::{
    CombatCardCandidate, CombatPips, CombatantState, SpellCardType,
};
use crate::domain_subsystem::{
    DomainSubsystem, PerceptionContext, SubsystemPriority, SubsystemStepResult, SubsystemTelemetry,
};
use crate::quest_domain::ZONE_COMMONS;
use crate::quest_route_synthesizer::QuestRouteSynthesizer;
use crate::vitals_recovery_manager::{RecoveryCycleAction, VitalsRecoveryManager};
use maelstrom_core::data_service::{CallError, MasterRegistry};

/// Engagement strategy for starting each combat farming encounter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FarmingTargetMode {
    /// Walk into roaming street mobs near `(x, y)`.
    StreetMobPatrol {
        patrol_point: (f64, f64),
        radius: f64,
    },
    /// Approach dungeon/boss sigil and press interact / stand on sigil.
    DungeonSigil {
        sigil_zone: String,
        sigil_coord: (f64, f64),
        #[serde(default)]
        sigil_name: String,
        #[serde(default)]
        interior_zone: String,
        #[serde(default)]
        wizard_id: u64,
    },
}

/// Facts verified for the current farming tick. The duel belongs to the observed local wizard.
#[derive(Debug, Clone, Copy)]
pub struct DungeonObservation<'a> {
    pub zone: &'a str,
    pub wizard_id: u64,
    pub owned_duel_id: Option<u64>,
}

/// Outer lifecycle phase of `CombatFarmingLoop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatFarmingPhase {
    Inactive,
    ApproachingTarget,
    InDuelCombat,
    PostCombatRecovery,
    RefillExcursionRequired,
    CompletedBudget,
}

/// Cumulative telemetry for combat farming runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombatFarmingStats {
    /// Includes any settled exit. Historical snapshots mislabeled this same counter as wins.
    #[serde(alias = "battles_won")]
    pub battles_exited: u32,
    pub total_rounds: u32,
    pub spells_enchanted: u32,
    pub potions_drunk: u32,
    pub refill_excursions: u32,
    pub vetoes_triggered: u32,
}

impl CombatFarmingStats {
    pub fn avg_rounds_per_battle(&self) -> f64 {
        if self.battles_exited == 0 {
            0.0
        } else {
            self.total_rounds as f64 / self.battles_exited as f64
        }
    }
}

/// Planned enchant + attack pair detected in hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantPairPlan {
    pub enchant_hand_index: usize,
    pub attack_hand_index: usize,
}

/// Step output produced by `CombatFarmingLoop`.
#[derive(Debug, Clone, PartialEq)]
pub struct CombatFarmingStepReceipt {
    pub phase: CombatFarmingPhase,
    pub events: Vec<InputEvent>,
    pub enchant_pair: Option<EnchantPairPlan>,
    pub combat_step: Option<CombatOrchestratorStep>,
    pub recovery_action: Option<RecoveryCycleAction>,
}

/// Complete outer+inner combat farming controller.
#[derive(Debug)]
pub struct CombatFarmingLoop {
    target_mode: FarmingTargetMode,
    max_battles: Option<u32>,
    phase: CombatFarmingPhase,
    soft_path: SoftPathTo,
    sigil_interact: Option<InteractPrimitive>,
    bound_duel: Option<u64>,
    combat: CombatSessionOrchestrator,
    vitals: VitalsRecoveryManager,
    route_synthesizer: QuestRouteSynthesizer,
    safety_veto: SafetyVetoFilter,
    was_in_combat: bool,
    first_exit_sample_ms: Option<f64>,
    stats: CombatFarmingStats,
    /// Registry that duel steps are called through.
    capabilities: MasterRegistry,
    refused_call: Option<CallError>,
}

impl CombatFarmingLoop {
    pub fn new(
        target_mode: FarmingTargetMode,
        max_battles: Option<u32>,
        combat: CombatSessionOrchestrator,
        vitals: VitalsRecoveryManager,
    ) -> Self {
        let initial_target = match &target_mode {
            FarmingTargetMode::StreetMobPatrol {
                patrol_point,
                radius,
            } => PathTarget::Coord {
                x: patrol_point.0,
                y: patrol_point.1,
                tolerance: *radius,
            },
            FarmingTargetMode::DungeonSigil { sigil_coord, .. } => PathTarget::Coord {
                x: sigil_coord.0,
                y: sigil_coord.1,
                tolerance: 2.5,
            },
        };
        let sigil_interact = match &target_mode {
            FarmingTargetMode::DungeonSigil { sigil_name, .. } => Some(InteractPrimitive::new(
                InteractFilter::Exact(sigil_name.clone()),
            )),
            FarmingTargetMode::StreetMobPatrol { .. } => None,
        };
        Self {
            target_mode,
            max_battles,
            phase: CombatFarmingPhase::Inactive,
            soft_path: SoftPathTo::new(initial_target),
            sigil_interact,
            bound_duel: None,
            combat,
            vitals,
            route_synthesizer: QuestRouteSynthesizer::new(),
            safety_veto: SafetyVetoFilter::default(),
            was_in_combat: false,
            first_exit_sample_ms: None,
            stats: CombatFarmingStats::default(),
            capabilities: crate::module_registries::registry(),
            refused_call: None,
        }
    }

    pub fn start(&mut self) {
        if self
            .max_battles
            .is_some_and(|max| self.stats.battles_exited >= max)
        {
            self.phase = CombatFarmingPhase::CompletedBudget;
        } else if self.phase == CombatFarmingPhase::Inactive {
            self.phase = CombatFarmingPhase::ApproachingTarget;
        }
    }

    pub fn stop(&mut self) -> Vec<InputEvent> {
        self.phase = CombatFarmingPhase::Inactive;
        self.reset_entry();
        self.was_in_combat = false;
        self.first_exit_sample_ms = None;
        let mut events = self.combat.abort();
        events.extend(self.soft_path.release());
        events
    }

    /// Why the latest duel step was not taken, if the registry refused the call.
    pub fn refused_call(&self) -> Option<CallError> {
        self.refused_call
    }

    pub fn phase(&self) -> CombatFarmingPhase {
        self.phase
    }

    pub fn stats(&self) -> &CombatFarmingStats {
        &self.stats
    }

    pub fn vitals_mut(&mut self) -> &mut VitalsRecoveryManager {
        &mut self.vitals
    }

    /// Scans `hand` for an `EnchantDamage` card + `DamageAoE` (or `DamageSingle`) pair.
    pub fn find_enchant_pair(hand: &[CombatCardCandidate]) -> Option<EnchantPairPlan> {
        let enchant = hand
            .iter()
            .find(|c| c.card_type == SpellCardType::EnchantDamage)?;
        let attack = hand
            .iter()
            .find(|c| c.card_type == SpellCardType::DamageAoE)
            .or_else(|| {
                hand.iter()
                    .find(|c| c.card_type == SpellCardType::DamageSingle)
            })?;
        Some(EnchantPairPlan {
            enchant_hand_index: enchant.slot_index,
            attack_hand_index: attack.slot_index,
        })
    }

    /// Advances the complete outer+inner combat farming loop by one tick.
    pub fn step(
        &mut self,
        now_ms: f64,
        pose: Option<&Pose2D>,
        in_combat: bool,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        prompt_text: Option<&str>,
        pips: Option<&CombatPips>,
        hand: Option<&[CombatCardCandidate]>,
        player: Option<&CombatantState>,
        enemies: Option<&[CombatantState]>,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> CombatFarmingStepReceipt {
        let context = PerceptionContext {
            now_ms,
            player_pose: pose,
            in_combat,
            health_ratio,
            mana_ratio,
            prompt_text,
            combat_pips: pips,
            combat_hand: hand,
            combat_player: player,
            combat_enemies: enemies,
            verified,
            is_loading: false,
            current_energy: 0,
        };
        self.step_with_dungeon_observation(&context, supervisor, None)
    }

    /// Dungeon visits require current zone and owner evidence. A visual combat flag alone cannot acquire a duel.
    pub fn step_with_dungeon_observation(
        &mut self,
        context: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
        dungeon: Option<DungeonObservation<'_>>,
    ) -> CombatFarmingStepReceipt {
        let PerceptionContext {
            now_ms,
            player_pose: pose,
            in_combat,
            health_ratio,
            mana_ratio,
            prompt_text,
            combat_pips: pips,
            combat_hand: hand,
            combat_player: player,
            combat_enemies: enemies,
            ..
        } = *context;
        let verified = context.verified && !context.is_loading;
        let mut events = Vec::new();

        if !verified || !now_ms.is_finite() {
            self.first_exit_sample_ms = None;
            return self.wait_for_observation();
        }

        // 1. Global Safety Veto
        if let SafetyVetoOutcome::Vetoed { dismiss_events, .. } =
            self.safety_veto.evaluate_prompt(prompt_text)
        {
            self.stats.vetoes_triggered += 1;
            return CombatFarmingStepReceipt {
                phase: self.phase,
                events: dismiss_events,
                enchant_pair: None,
                combat_step: None,
                recovery_action: None,
            };
        }

        if self.phase == CombatFarmingPhase::Inactive
            || self.phase == CombatFarmingPhase::CompletedBudget
        {
            return CombatFarmingStepReceipt {
                phase: self.phase,
                events,
                enchant_pair: None,
                combat_step: None,
                recovery_action: None,
            };
        }

        if let FarmingTargetMode::DungeonSigil {
            sigil_zone,
            sigil_name,
            interior_zone,
            wizard_id,
            ..
        } = &self.target_mode
        {
            let Some(observed) = dungeon else {
                return self.wait_for_observation();
            };
            if *wizard_id == 0
                || observed.wizard_id != *wizard_id
                || sigil_name.trim().is_empty()
                || sigil_zone.is_empty()
                || interior_zone.is_empty()
                || sigil_zone == interior_zone
            {
                return self.wait_for_observation();
            }
            if in_combat {
                let Some(duel) = observed.owned_duel_id.filter(|id| *id != 0) else {
                    return self.wait_for_observation();
                };
                if observed.zone != interior_zone
                    || self.bound_duel.is_some_and(|prior| prior != duel)
                {
                    return self.wait_for_observation();
                }
                self.bound_duel = Some(duel);
            } else {
                let waiting_at_entrance =
                    !self.was_in_combat && self.phase == CombatFarmingPhase::ApproachingTarget;
                let entrance_ready = observed.zone == sigil_zone
                    && pose.is_some_and(|p| p.x.is_finite() && p.y.is_finite())
                    && self
                        .sigil_interact
                        .as_ref()
                        .is_some_and(|p| p.phase != InteractPhase::Dispatched);
                if observed.owned_duel_id.is_some()
                    || (observed.zone != sigil_zone && observed.zone != interior_zone)
                    || (waiting_at_entrance && !entrance_ready)
                {
                    return self.wait_for_observation();
                }
            }
        }

        // Budget a disappearance only when the flag stays clear on two increasing
        // observation ticks. The visual feed cannot identify a winner or prove a kill.
        if in_combat {
            self.first_exit_sample_ms = None;
        }
        if self.was_in_combat && !in_combat {
            match self.first_exit_sample_ms {
                Some(first) if now_ms > first => {}
                Some(_) => return self.wait_for_observation(),
                None => {
                    self.first_exit_sample_ms = Some(now_ms);
                    return self.wait_for_observation();
                }
            }
            self.was_in_combat = false;
            self.reset_entry();
            self.first_exit_sample_ms = None;
            self.stats.battles_exited += 1;
            let _ = self.combat.step(
                now_ms,
                false,
                health_ratio,
                None,
                None,
                None,
                None,
                supervisor,
                verified,
            );

            if let Some(max) = self.max_battles {
                if self.stats.battles_exited >= max {
                    self.phase = CombatFarmingPhase::CompletedBudget;
                    events.extend(self.soft_path.release());
                    return CombatFarmingStepReceipt {
                        phase: self.phase,
                        events,
                        enchant_pair: None,
                        combat_step: None,
                        recovery_action: None,
                    };
                }
            }
            self.phase = CombatFarmingPhase::PostCombatRecovery;
        }

        // 3. Active Duel Execution
        if in_combat {
            if !self.was_in_combat {
                self.was_in_combat = true;
                events.extend(self.soft_path.release());
            }
            self.phase = CombatFarmingPhase::InDuelCombat;

            let enchant_pair = hand.and_then(Self::find_enchant_pair);
            if enchant_pair.is_some() {
                self.stats.spells_enchanted += 1;
            }

            let called = self.capabilities.call_mut::<TurnExecute, _>(
                &mut self.combat,
                TurnExecutionRequest {
                    now_ms,
                    in_combat_visual: true,
                    health_ratio,
                    pips,
                    hand,
                    player,
                    enemies,
                    supervisor,
                    is_verified: verified,
                },
            );
            self.refused_call = called.as_ref().err().copied();
            let combat_step = match called {
                Ok(step) => {
                    if step.action_submitted {
                        self.stats.total_rounds += 1;
                    }
                    events.extend(step.events.clone());
                    Some(step)
                }
                Err(_) => {
                    events.extend(self.combat.abort());
                    None
                }
            };

            return CombatFarmingStepReceipt {
                phase: self.phase,
                events,
                enchant_pair,
                combat_step,
                recovery_action: None,
            };
        }

        // 4. Post-Combat Vitals Check & Potion/Fountain Recovery
        if self.phase == CombatFarmingPhase::PostCombatRecovery {
            let valid_ratio = |ratio: &f64| (0.0..=1.0).contains(ratio);
            let (Some(h), Some(m)) = (
                health_ratio.filter(valid_ratio),
                mana_ratio.filter(valid_ratio),
            ) else {
                return self.wait_for_observation();
            };
            let zone = match &self.target_mode {
                FarmingTargetMode::DungeonSigil { sigil_zone, .. } => sigil_zone.as_str(),
                FarmingTargetMode::StreetMobPatrol { .. } => ZONE_COMMONS,
            };
            let rec = self.vitals.step(
                now_ms,
                health_ratio,
                mana_ratio,
                zone,
                pose,
                None,
                &self.route_synthesizer,
            );
            match &rec {
                RecoveryCycleAction::None => {
                    let cfg = self.vitals.config();
                    if !self.vitals.is_recovering()
                        && h >= cfg.min_safe_health_ratio
                        && m >= cfg.min_safe_mana_ratio
                    {
                        self.phase = CombatFarmingPhase::ApproachingTarget;
                    } else {
                        return CombatFarmingStepReceipt {
                            phase: self.phase,
                            events,
                            enchant_pair: None,
                            combat_step: None,
                            recovery_action: Some(rec),
                        };
                    }
                }
                RecoveryCycleAction::DrinkPotion {
                    events: potion_events,
                    ..
                } => {
                    self.stats.potions_drunk += 1;
                    events.extend(potion_events.clone());
                    return CombatFarmingStepReceipt {
                        phase: self.phase,
                        events,
                        enchant_pair: None,
                        combat_step: None,
                        recovery_action: Some(rec),
                    };
                }
                RecoveryCycleAction::DivertToRefill { .. } => {
                    self.stats.refill_excursions += 1;
                    self.phase = CombatFarmingPhase::RefillExcursionRequired;
                    return CombatFarmingStepReceipt {
                        phase: self.phase,
                        events,
                        enchant_pair: None,
                        combat_step: None,
                        recovery_action: Some(rec),
                    };
                }
                RecoveryCycleAction::ExecuteRefill {
                    events: refill_events,
                } => {
                    self.stats.refill_excursions += 1;
                    self.phase = CombatFarmingPhase::RefillExcursionRequired;
                    events.extend(refill_events.clone());
                    return CombatFarmingStepReceipt {
                        phase: self.phase,
                        events,
                        enchant_pair: None,
                        combat_step: None,
                        recovery_action: Some(rec),
                    };
                }
                RecoveryCycleAction::ResumeQuest { .. } => {
                    self.phase = CombatFarmingPhase::ApproachingTarget;
                }
            }
        }

        // 5. Approach Mob Patrol or Dungeon Sigil
        if self.phase == CombatFarmingPhase::ApproachingTarget {
            if let FarmingTargetMode::DungeonSigil { sigil_zone, .. } = &self.target_mode {
                if dungeon.is_none_or(|obs| obs.zone != sigil_zone) {
                    return self.wait_for_observation();
                }
            }
            self.soft_path.arrived = false;
            events.extend(self.soft_path.step(pose, supervisor, verified));
            if let Some(interact) = &mut self.sigil_interact {
                if self.soft_path.arrived {
                    events.extend(interact.step(
                        prompt_text,
                        supervisor,
                        &mut self.safety_veto,
                        verified,
                    ));
                }
            }
        }

        CombatFarmingStepReceipt {
            phase: self.phase,
            events,
            enchant_pair: None,
            combat_step: None,
            recovery_action: None,
        }
    }

    fn reset_entry(&mut self) {
        self.bound_duel = None;
        if let Some(interact) = &mut self.sigil_interact {
            interact.phase = InteractPhase::AwaitingPrompt;
        }
    }

    fn wait_for_observation(&mut self) -> CombatFarmingStepReceipt {
        CombatFarmingStepReceipt {
            phase: self.phase,
            events: self.soft_path.release(),
            enchant_pair: None,
            combat_step: None,
            recovery_action: None,
        }
    }
}

impl DomainSubsystem for CombatFarmingLoop {
    fn name(&self) -> &'static str {
        "combat_farming_loop"
    }

    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if self.phase == CombatFarmingPhase::Inactive
            || self.phase == CombatFarmingPhase::CompletedBudget
        {
            SubsystemPriority::Disabled
        } else if ctx.in_combat {
            SubsystemPriority::CriticalCombat
        } else {
            SubsystemPriority::ActiveSession
        }
    }

    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let r = self.step_with_dungeon_observation(ctx, supervisor, None);
        SubsystemStepResult {
            events: r.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }

    fn stop(&mut self) -> Vec<InputEvent> {
        self.stop()
    }

    fn adopt_capabilities(&mut self, registry: &MasterRegistry) {
        self.capabilities = registry.clone();
        self.combat.set_capabilities(registry.clone());
    }

    fn telemetry(&self) -> SubsystemTelemetry {
        let phase_label = match self.phase {
            CombatFarmingPhase::Inactive => "Inactive",
            CombatFarmingPhase::ApproachingTarget => "ApproachingTarget",
            CombatFarmingPhase::InDuelCombat => "InDuelCombat",
            CombatFarmingPhase::PostCombatRecovery => "PostCombatRecovery",
            CombatFarmingPhase::RefillExcursionRequired => "RefillExcursionRequired",
            CombatFarmingPhase::CompletedBudget => "CompletedBudget",
        };
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label,
            // A visual exit has no wizard-bound result. Consumers must use the
            // Battle card's explicit terminal receipt to credit quest or farm wins.
            actions_completed: 0,
            is_active: !matches!(
                self.phase,
                CombatFarmingPhase::Inactive | CombatFarmingPhase::CompletedBudget
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_session_orchestrator::CombatOrchestratorConfig;
    use crate::combat_turn_evaluator::{CombatTurnEvaluator, MagicSchool};
    use crate::vitals_recovery_manager::VitalsRecoveryConfig;
    use maelstrom_core::dispatch_supervisor::OperatingMode;
    use maelstrom_core::normalized_interaction::{
        InteractionViewport, NormalizedInteractionScaler,
    };

    fn make_loop(
        max_battles: Option<u32>,
        potions: u32,
    ) -> (CombatFarmingLoop, DispatchSupervisor) {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        let combat = CombatSessionOrchestrator::new(
            CombatOrchestratorConfig::default(),
            CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
            NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720)),
            42,
        );
        let mut vitals = VitalsRecoveryManager::new(VitalsRecoveryConfig::default());
        vitals.set_available_potions(potions);
        let loop_eng = CombatFarmingLoop::new(
            FarmingTargetMode::StreetMobPatrol {
                patrol_point: (10.0, 0.0),
                radius: 2.0,
            },
            max_battles,
            combat,
            vitals,
        );
        (loop_eng, sup)
    }

    #[test]
    fn duel_step_is_not_taken_once_the_combat_session_is_withdrawn() {
        let (mut farm, supervisor) = make_loop(Some(1), 1);
        farm.start();
        let ctx = PerceptionContext {
            now_ms: 100.0,
            player_pose: None,
            prompt_text: None,
            in_combat: true,
            is_loading: false,
            health_ratio: Some(1.0),
            mana_ratio: Some(1.0),
            current_energy: 0,
            combat_pips: None,
            combat_hand: None,
            combat_player: None,
            combat_enemies: None,
            verified: true,
        };
        let taken = farm.step_with_dungeon_observation(&ctx, &supervisor, None);
        assert!(taken.combat_step.is_some());
        let mut withdrawn = crate::module_registries::registry();
        assert!(withdrawn.unregister(crate::combat_session_orchestrator::REGISTRY.module));
        DomainSubsystem::adopt_capabilities(&mut farm, &withdrawn);
        let refused = farm.step_with_dungeon_observation(&ctx, &supervisor, None);
        assert!(refused.combat_step.is_none());
        assert_eq!(
            farm.refused_call(),
            Some(CallError::Unprovided("w101.combat.turn-execution"))
        );
    }

    #[test]
    fn named_sigil_requires_the_exterior_then_the_wizards_own_interior_duel() {
        let (street, supervisor) = make_loop(Some(1), 1);
        let card: serde_json::Value =
            serde_json::from_str(include_str!("../../../games/w101/cards/twofaces-lair.json"))
                .unwrap();
        let settings = &card["settings"];
        let mode = FarmingTargetMode::DungeonSigil {
            sigil_zone: "Bastion".into(),
            sigil_coord: (10.0, 0.0),
            sigil_name: settings["destination"].as_str().unwrap().into(),
            interior_zone: settings["interiorZone"].as_str().unwrap().into(),
            wizard_id: 42,
        };
        let mut farm = CombatFarmingLoop::new(mode, Some(1), street.combat, street.vitals);
        farm.start();
        let pose = Pose2D {
            x: 10.0,
            y: 0.0,
            yaw_rad: 0.0,
        };
        let exterior = DungeonObservation {
            zone: "Bastion",
            wizard_id: 42,
            owned_duel_id: None,
        };
        let inside = DungeonObservation {
            zone: "Khrysalis/Interiors/KR_Z00_TwoFaced",
            ..exterior
        };
        let duel = DungeonObservation {
            owned_duel_id: Some(7),
            ..inside
        };
        let mut tick = |in_combat, prompt, facts| {
            let context = PerceptionContext {
                now_ms: 100.0,
                player_pose: Some(&pose),
                prompt_text: Some(prompt),
                in_combat,
                is_loading: false,
                health_ratio: Some(1.0),
                mana_ratio: Some(1.0),
                current_energy: 0,
                combat_pips: None,
                combat_hand: None,
                combat_player: None,
                combat_enemies: None,
                verified: true,
            };
            farm.step_with_dungeon_observation(&context, &supervisor, facts)
        };
        for name in ["Mini Game Sigil", "Twoface's Lair Annex"] {
            assert!(tick(false, name, Some(exterior)).events.is_empty());
        }
        assert!(tick(false, "Twoface's Lair", None).events.is_empty());
        assert_eq!(
            tick(false, "Twoface's Lair", Some(exterior)).events,
            [
                InputEvent::KeyDown { key_code: 0x58 },
                InputEvent::KeyUp { key_code: 0x58 }
            ]
        );
        assert!(tick(false, "Twoface's Lair", Some(exterior))
            .events
            .is_empty());
        assert!(tick(true, "", Some(inside)).combat_step.is_none());
        assert!(tick(
            true,
            "",
            Some(DungeonObservation {
                wizard_id: 43,
                ..duel
            })
        )
        .combat_step
        .is_none());
        assert!(tick(
            true,
            "",
            Some(DungeonObservation {
                zone: "Bastion",
                ..duel
            })
        )
        .combat_step
        .is_none());
        assert!(tick(true, "", Some(duel)).combat_step.is_some());
        assert!(tick(
            true,
            "",
            Some(DungeonObservation {
                owned_duel_id: Some(8),
                ..duel
            })
        )
        .combat_step
        .is_none());
    }

    #[test]
    fn farming_cycle_ends_on_observed_exit_without_awarding_a_win() {
        let (mut eng, sup) = make_loop(Some(1), 1);
        eng.start();
        assert_eq!(eng.phase(), CombatFarmingPhase::ApproachingTarget);

        // 1. Approach mob patrol
        let far_pose = Pose2D {
            x: 0.0,
            y: 0.0,
            yaw_rad: 0.0,
        };
        let r1 = eng.step(
            100.0,
            Some(&far_pose),
            false,
            Some(1.0),
            Some(1.0),
            None,
            None,
            None,
            None,
            None,
            &sup,
            true,
        );
        assert!(r1.events.contains(&InputEvent::KeyDown { key_code: 0x57 }));

        // 2. Duel starts; enchant pair detected
        let hand = vec![
            CombatCardCandidate::new(
                0,
                "Colossal",
                MagicSchool::Sun,
                0,
                SpellCardType::EnchantDamage,
            )
            .with_damage(275.0),
            CombatCardCandidate::new(
                1,
                "Meteor Strike",
                MagicSchool::Fire,
                4,
                SpellCardType::DamageAoE,
            )
            .with_damage(330.0),
        ];
        let r2 = eng.step(
            200.0,
            Some(&far_pose),
            true,
            Some(0.9),
            Some(0.9),
            None,
            None,
            Some(&hand),
            None,
            None,
            &sup,
            true,
        );
        assert_eq!(r2.phase, CombatFarmingPhase::InDuelCombat);
        assert_eq!(
            r2.enchant_pair,
            Some(EnchantPairPlan {
                enchant_hand_index: 0,
                attack_hand_index: 1
            })
        );
        assert_eq!(eng.stats().spells_enchanted, 1);

        // A second clear sample settles an exit. Neither one says who won.
        tick(&mut eng, &sup, 900.0, false, false);
        let r3 = eng.step(
            1000.0,
            Some(&far_pose),
            false,
            Some(0.8),
            Some(0.8),
            None,
            None,
            None,
            None,
            None,
            &sup,
            true,
        );
        assert_eq!(r3.phase, CombatFarmingPhase::CompletedBudget);
        assert_eq!(eng.stats().battles_exited, 1);
        assert_eq!(eng.telemetry().actions_completed, 0);
    }

    #[test]
    fn test_potion_exhaustion_triggers_refill_excursion() {
        let (mut eng, sup) = make_loop(Some(5), 0);
        eng.start();
        let pose = Pose2D {
            x: 10.0,
            y: 0.0,
            yaw_rad: 0.0,
        };

        // Low health and no potions trigger a refill after the exit settles.
        let _ = eng.step(
            100.0,
            Some(&pose),
            true,
            Some(0.2),
            Some(0.5),
            None,
            None,
            None,
            None,
            None,
            &sup,
            true,
        );
        tick(&mut eng, &sup, 490.0, false, false);
        let r_exit = eng.step(
            500.0,
            Some(&pose),
            false,
            Some(0.2),
            Some(0.5),
            None,
            None,
            None,
            None,
            None,
            &sup,
            true,
        );
        assert_eq!(r_exit.phase, CombatFarmingPhase::RefillExcursionRequired);
        assert!(matches!(
            r_exit.recovery_action,
            Some(RecoveryCycleAction::DivertToRefill { .. })
        ));
        assert_eq!(eng.stats().battles_exited, 1);
        assert_eq!(eng.stats().refill_excursions, 1);

        // Subsequent idle tick holds RefillExcursionRequired idempotently without double-counting
        let r_rec = eng.step(
            600.0,
            Some(&pose),
            false,
            Some(0.2),
            Some(0.5),
            None,
            None,
            None,
            None,
            None,
            &sup,
            true,
        );
        assert_eq!(r_rec.phase, CombatFarmingPhase::RefillExcursionRequired);
        assert_eq!(eng.stats().refill_excursions, 1);
    }

    fn tick(
        eng: &mut CombatFarmingLoop,
        supervisor: &DispatchSupervisor,
        now_ms: f64,
        in_combat: bool,
        is_loading: bool,
    ) -> SubsystemStepResult {
        let context = PerceptionContext {
            now_ms,
            in_combat,
            is_loading,
            verified: true,
            player_pose: None,
            prompt_text: None,
            health_ratio: Some(1.0),
            mana_ratio: Some(1.0),
            current_energy: 0,
            combat_pips: None,
            combat_hand: None,
            combat_player: None,
            combat_enemies: None,
        };
        DomainSubsystem::step(eng, &context, supervisor)
    }

    #[test]
    fn loading_duplicate_samples_and_a_returning_hand_cannot_spend_an_attempt() {
        let (mut eng, sup) = make_loop(Some(1), 0);
        eng.start();
        for (time, combat, loading) in [
            (1., true, false),
            (2., false, false),
            (3., false, true),
            (4., false, false),
            (4., false, false),
            (3., false, false),
            (5., true, false),
            (6., false, false),
        ] {
            let result = tick(&mut eng, &sup, time, combat, loading);
            assert_eq!(eng.phase(), CombatFarmingPhase::InDuelCombat);
            assert_eq!(eng.stats().battles_exited, 0);
            assert!(result.events.is_empty());
        }
        tick(&mut eng, &sup, 7., false, false);
        tick(&mut eng, &sup, 8., false, false);
        assert_eq!(eng.stats().battles_exited, 1);
        assert_eq!(eng.telemetry().actions_completed, 0);
        assert_eq!(eng.phase(), CombatFarmingPhase::CompletedBudget);
    }

    #[test]
    fn legacy_exit_counts_remain_readable_and_zero_budget_never_engages() {
        let legacy = serde_json::json!({"battles_won": 2, "total_rounds": 6, "spells_enchanted": 0,
            "potions_drunk": 0, "refill_excursions": 0, "vetoes_triggered": 0});
        let stats: CombatFarmingStats = serde_json::from_value(legacy).unwrap();
        assert_eq!(stats.avg_rounds_per_battle(), 3.0);
        let serialized = serde_json::to_value(&stats).unwrap();
        assert_eq!(serialized["battles_exited"], 2);
        assert!(serialized.get("battles_won").is_none());
        let (mut eng, sup) = make_loop(Some(0), 1);
        eng.start();
        assert_eq!(eng.phase(), CombatFarmingPhase::CompletedBudget);
        assert!(tick(&mut eng, &sup, 1., false, false).events.is_empty());
    }

    #[test]
    fn missing_or_invalid_vitals_after_exit_wait_before_reengaging() {
        let (mut eng, sup) = make_loop(Some(2), 1);
        eng.start();
        tick(&mut eng, &sup, 1., true, false);
        tick(&mut eng, &sup, 2., false, false);
        for (time, health, mana) in [
            (3., None, Some(1.)),
            (4., Some(1.), Some(f64::NAN)),
            (5., Some(-0.1), Some(1.)),
            (6., Some(1.), None),
        ] {
            let r = eng.step(
                time, None, false, health, mana, None, None, None, None, None, &sup, true,
            );
            assert_eq!(r.phase, CombatFarmingPhase::PostCombatRecovery);
            assert!(r.events.is_empty());
        }
        tick(&mut eng, &sup, 7., false, false);
        assert_eq!(eng.phase(), CombatFarmingPhase::ApproachingTarget);
        assert_eq!(eng.stats().battles_exited, 1);
    }
}
