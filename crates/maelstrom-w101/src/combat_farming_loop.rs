//! `combat_farming_loop`: End-to-end Wizard101 combat farming orchestrator.
//!
//! Unifies the complete outer & inner farming cycle:
//! 1. Engagement (`ApproachingTarget` -> `SoftPathTo` / sigil `InteractPrimitive`)
//! 2. In-Duel Execution (`InDuelCombat` -> pre-enchant pairing + `CombatSessionOrchestrator`)
//! 3. Post-Battle Vitals & Fountain Recovery (`PostCombatRecovery` via `VitalsRecoveryManager`)
//! 4. Loop Budget & Telemetry (`battles_won`, `spells_enchanted`, `potions_drunk`, `max_battles`)

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::primitives::{InteractFilter, InteractPrimitive, PathTarget, SoftPathTo};
use maelstrom_core::safety_veto::{SafetyVetoFilter, SafetyVetoOutcome};
use maelstrom_core::steering::Pose2D;
use maelstrom_core::InputEvent;

use crate::combat_session_orchestrator::{CombatOrchestratorStep, CombatSessionOrchestrator};
use crate::combat_turn_evaluator::{
    CombatCardCandidate, CombatPips, CombatantState, SpellCardType,
};
use crate::domain_subsystem::{
    DomainSubsystem, PerceptionContext, SubsystemPriority, SubsystemStepResult, SubsystemTelemetry,
};
use crate::quest_domain::ZONE_COMMONS;
use crate::quest_route_synthesizer::QuestRouteSynthesizer;
use crate::vitals_recovery_manager::{RecoveryCycleAction, VitalsRecoveryManager};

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
    },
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
    pub battles_won: u32,
    pub total_rounds: u32,
    pub spells_enchanted: u32,
    pub potions_drunk: u32,
    pub refill_excursions: u32,
    pub vetoes_triggered: u32,
}

impl CombatFarmingStats {
    pub fn avg_rounds_per_battle(&self) -> f64 {
        if self.battles_won == 0 {
            0.0
        } else {
            self.total_rounds as f64 / self.battles_won as f64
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
    sigil_interact: InteractPrimitive,
    combat: CombatSessionOrchestrator,
    vitals: VitalsRecoveryManager,
    route_synthesizer: QuestRouteSynthesizer,
    safety_veto: SafetyVetoFilter,
    was_in_combat: bool,
    stats: CombatFarmingStats,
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
        Self {
            target_mode,
            max_battles,
            phase: CombatFarmingPhase::Inactive,
            soft_path: SoftPathTo::new(initial_target),
            sigil_interact: InteractPrimitive::new(InteractFilter::AnyPrompt),
            combat,
            vitals,
            route_synthesizer: QuestRouteSynthesizer::new(),
            safety_veto: SafetyVetoFilter::default(),
            was_in_combat: false,
            stats: CombatFarmingStats::default(),
        }
    }

    pub fn start(&mut self) {
        self.phase = CombatFarmingPhase::ApproachingTarget;
    }

    pub fn stop(&mut self) -> Vec<InputEvent> {
        self.phase = CombatFarmingPhase::Inactive;
        self.was_in_combat = false;
        self.soft_path.release()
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
        let mut events = Vec::new();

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

        // 2. Duel Transition Detection (Victory / Exit)
        if self.was_in_combat && !in_combat {
            self.was_in_combat = false;
            self.stats.battles_won += 1;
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
                if self.stats.battles_won >= max {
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

            let combat_step = self.combat.step(
                now_ms,
                true,
                health_ratio,
                pips,
                hand,
                player,
                enemies,
                supervisor,
                verified,
            );
            if combat_step.action_submitted {
                self.stats.total_rounds += 1;
            }
            events.extend(combat_step.events.clone());

            return CombatFarmingStepReceipt {
                phase: self.phase,
                events,
                enchant_pair,
                combat_step: Some(combat_step),
                recovery_action: None,
            };
        }

        // 4. Post-Combat Vitals Check & Potion/Fountain Recovery
        if self.phase == CombatFarmingPhase::PostCombatRecovery {
            let h = health_ratio.unwrap_or(1.0);
            let m = mana_ratio.unwrap_or(1.0);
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
            events.extend(self.soft_path.step(pose, supervisor, verified));
            if matches!(self.target_mode, FarmingTargetMode::DungeonSigil { .. })
                && self.soft_path.arrived
            {
                events.extend(self.sigil_interact.step(
                    prompt_text,
                    supervisor,
                    &mut self.safety_veto,
                    verified,
                ));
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
        let r = self.step(
            ctx.now_ms,
            ctx.player_pose,
            ctx.in_combat,
            ctx.health_ratio,
            ctx.mana_ratio,
            ctx.prompt_text,
            ctx.combat_pips,
            ctx.combat_hand,
            ctx.combat_player,
            ctx.combat_enemies,
            supervisor,
            ctx.verified,
        );
        SubsystemStepResult {
            events: r.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }

    fn stop(&mut self) -> Vec<InputEvent> {
        self.stop()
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
            actions_completed: self.stats.battles_won,
            is_active: self.phase != CombatFarmingPhase::Inactive,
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
    fn test_full_farming_cycle_engagement_enchant_victory_and_recovery() {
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

        // 3. Duel finishes -> budget 1 reached -> CompletedBudget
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
        assert_eq!(eng.stats().battles_won, 1);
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

        // Enter & win 1 battle with low health and 0 potions -> triggers immediate refill diversion on exit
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
        assert_eq!(eng.stats().battles_won, 1);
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
}
