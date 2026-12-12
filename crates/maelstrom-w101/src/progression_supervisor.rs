//! `progression_supervisor`: Top-level Tutorial-to-Endgame progression arbiter.
//!
//! Arbitrates between scripted tutorial popups, NPC dialogue, active turn-based combat,
//! out-of-combat vitals recovery (potions / Commons refill), inventory/gold overflow
//! detours, safe-zone `DeckProfileTag` switching (`MobAoE` vs `BossFeint` vs `SchoolPrism`),
//! level-gated training/gear milestones (Feint Lv26, Olympus Lv30, Sun Enchants Lv50/64/110),
//! and active quest objective execution (`W101QuestFact`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.progression.arbitrate",
        inputs: &["progression-context"],
        outputs: &["progression-decision"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Resources,
            maelstrom_core::data_service::DataTopic::Intent,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::String;
use serde::{Deserialize, Serialize};

use maelstrom_core::goap::DeckProfileTag;

use crate::combat_turn_evaluator::MagicSchool;
use crate::quest_interpreter::{QuestArchetype, W101QuestFact};

/// Macro progression stage from Tutorial (Lv1) through Endgame (Lv170+).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgressionStage {
    Tutorial,
    Arc1WizardCityToDragonspyre,
    Arc2CelestiaToKhrysalis,
    Arc3PolarisToEmpyrea,
    Arc4Endgame,
}

/// High-leverage training or gear milestones triggered automatically at level thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgressionMilestone {
    TrainFeintLv26,
    FarmSkyIronHastaLv30,
    TrainGargantuanLv50,
    FarmWaterworksGearLv60,
    TrainColossalLv64,
    FarmDarkmoorGearLv100,
    TrainEpicLv110,
}

/// Complete observed world/character state fed into `ProgressionSupervisor::evaluate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressionContext {
    pub level: u32,
    pub school: MagicSchool,
    pub tutorial_active: bool,
    pub tutorial_prompt_id: Option<String>,
    pub dialogue_open: bool,
    pub in_combat: bool,
    pub in_dungeon_instance: bool,
    /// A request that leaves this out is not safe: detours and deck swaps need it stated.
    #[serde(default)]
    pub is_safe_from_mobs: bool,
    /// Observed health ratio in `0.0..=1.0`, or `None` when unread/stale.
    /// Owner 2026-12-03 rule: unread vitals may roam, never engage; never default to full (`1.0`).
    pub health_ratio: Option<f64>,
    /// Observed mana ratio in `0.0..=1.0`, or `None` when unread/stale.
    /// Owner 2026-12-03 rule: unread vitals may roam, never engage; never default to full (`1.0`).
    pub mana_ratio: Option<f64>,
    pub potions_available: u32,
    /// A character switch invalidated cached health or mana. Wait for this wizard's readings.
    pub awaiting_owner_vitals: bool,
    /// Recovery needs the new wizard's usable bottle count only when a vital is low.
    pub awaiting_owner_potions: bool,
    pub backpack_used: u32,
    pub backpack_max: u32,
    pub current_gold: u32,
    pub max_gold: u32,
    pub active_deck_tag: DeckProfileTag,
    pub gear_damage_bonus: f64,
    pub has_feint_trained: bool,
    pub has_sky_iron_hasta: bool,
    pub highest_sun_enchant_bonus: u32,
    pub target_enemy_school: Option<MagicSchool>,
    pub active_quest: Option<W101QuestFact>,
}

impl Default for ProgressionContext {
    fn default() -> Self {
        Self {
            level: 1,
            school: MagicSchool::Fire,
            tutorial_active: false,
            tutorial_prompt_id: None,
            dialogue_open: false,
            in_combat: false,
            in_dungeon_instance: false,
            is_safe_from_mobs: true,
            health_ratio: None,
            mana_ratio: None,
            potions_available: 2,
            awaiting_owner_vitals: false,
            awaiting_owner_potions: false,
            backpack_used: 10,
            backpack_max: 80,
            current_gold: 1_000,
            max_gold: 50_000,
            active_deck_tag: DeckProfileTag::MobAoE,
            gear_damage_bonus: 0.0,
            has_feint_trained: false,
            has_sky_iron_hasta: false,
            highest_sun_enchant_bonus: 0,
            target_enemy_school: None,
            active_quest: None,
        }
    }
}

/// Selected top-level progression action with rationale for Maelstrom telemetry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressionDecision {
    pub stage: ProgressionStage,
    pub action: ProgressionAction,
    pub rationale: String,
}

/// Concrete high-level action selected by `ProgressionSupervisor`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ProgressionAction {
    CompleteTutorialPrompt {
        prompt_id: String,
    },
    AdvanceDialogue,
    ExecuteCombatTurn,
    ConsumePotion,
    DivertToCommonsRefill,
    DivertToInventoryCleanup {
        backpack_used: u32,
        backpack_max: u32,
    },
    DivertToGoldSink {
        current_gold: u32,
        max_gold: u32,
    },
    SwapDeckProfile {
        from: DeckProfileTag,
        to: DeckProfileTag,
    },
    TakeMilestoneDetour {
        milestone: ProgressionMilestone,
        target_zone: String,
    },
    NavigateAndInteract {
        zone: String,
        target: String,
        archetype: QuestArchetype,
    },
    EngageQuestMobs {
        zone: String,
        target_mob: String,
        remaining: u32,
    },
    EnterSigilInstance {
        zone: String,
        target: String,
    },
    IdleAwaitQuest,
    /// Reobserve a tracked objective without dispatching an interaction.
    AwaitQuestEvidence,
    /// Reobserve the active wizard's resources before choosing recovery or resuming travel.
    AwaitResourceEvidence,
}

/// Threshold configuration for `ProgressionSupervisor`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressionConfig {
    pub min_safe_health_ratio: f64,
    pub min_safe_mana_ratio: f64,
    pub backpack_cleanup_ratio: f64,
    pub gold_sink_ratio: f64,
    pub enable_milestone_detours: bool,
}

/// One `progression_policy` value from the W101 pack (`games/w101/vitals_policy.json`), or
/// `closed` if the embedded file ever fails to parse: vitals floors of 1.0 hold for recovery,
/// and ratios of 2.0 are never reached, so no cleanup or gold sink starts on a guessed number.
fn pack_progression(key: &str, closed: f64) -> f64 {
    maelstrom_core::policy_tables::PackPolicy::parse(
        crate::vitals_recovery_manager::PACK_VITALS_POLICY,
        "/progression_policy",
    )
    .and_then(|p| p.number(key))
    .unwrap_or(closed)
}

impl Default for ProgressionConfig {
    fn default() -> Self {
        Self {
            min_safe_health_ratio: pack_progression("min_safe_health_ratio", 1.0),
            min_safe_mana_ratio: pack_progression("min_safe_mana_ratio", 1.0),
            backpack_cleanup_ratio: pack_progression("backpack_cleanup_ratio", 2.0),
            gold_sink_ratio: pack_progression("gold_sink_ratio", 2.0),
            enable_milestone_detours: true,
        }
    }
}

/// Stateless, deterministic Tutorial-to-Endgame progression supervisor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ProgressionSupervisor {
    pub config: ProgressionConfig,
}

impl ProgressionSupervisor {
    pub fn new(config: ProgressionConfig) -> Self {
        Self { config }
    }

    /// Classifies the wizard's current macro progression stage.
    pub fn classify_stage(ctx: &ProgressionContext) -> ProgressionStage {
        if ctx.tutorial_active {
            ProgressionStage::Tutorial
        } else if ctx.level < 50 {
            ProgressionStage::Arc1WizardCityToDragonspyre
        } else if ctx.level <= 100 {
            ProgressionStage::Arc2CelestiaToKhrysalis
        } else if ctx.level <= 130 {
            ProgressionStage::Arc3PolarisToEmpyrea
        } else {
            ProgressionStage::Arc4Endgame
        }
    }

    /// Recommends the required `DeckProfileTag` for the upcoming encounter/quest.
    pub fn recommend_deck_tag(ctx: &ProgressionContext) -> DeckProfileTag {
        if ctx.target_enemy_school == Some(ctx.school) && ctx.level >= 8 {
            return DeckProfileTag::SchoolPrism;
        }
        if let Some(q) = &ctx.active_quest {
            if q.archetype == QuestArchetype::BossSigilInstance {
                return DeckProfileTag::BossFeint;
            }
        }
        DeckProfileTag::MobAoE
    }

    /// Checks whether a high-leverage spell training or gear milestone is due.
    pub fn check_milestone(
        ctx: &ProgressionContext,
    ) -> Option<(ProgressionMilestone, &'static str)> {
        if ctx.level >= 110 && ctx.highest_sun_enchant_bonus < 300 {
            return Some((ProgressionMilestone::TrainEpicLv110, "Arcanum"));
        }
        if ctx.level >= 100 && ctx.gear_damage_bonus < 0.75 {
            return Some((ProgressionMilestone::FarmDarkmoorGearLv100, "Darkmoor"));
        }
        if ctx.level >= 64 && ctx.highest_sun_enchant_bonus < 275 {
            return Some((
                ProgressionMilestone::TrainColossalLv64,
                "Zafaria_DrumJungle",
            ));
        }
        if ctx.level >= 60 && ctx.gear_damage_bonus < 0.45 {
            return Some((
                ProgressionMilestone::FarmWaterworksGearLv60,
                "CrabAlley_Waterworks",
            ));
        }
        if ctx.level >= 50 && ctx.highest_sun_enchant_bonus < 225 {
            return Some((
                ProgressionMilestone::TrainGargantuanLv50,
                "Celestia_BaseCamp",
            ));
        }
        if ctx.level >= 30 && !ctx.has_sky_iron_hasta && ctx.level < 60 {
            return Some((
                ProgressionMilestone::FarmSkyIronHastaLv30,
                "Aquila_MountOlympus",
            ));
        }
        if ctx.level >= 26 && !ctx.has_feint_trained && ctx.school != MagicSchool::Death {
            return Some((
                ProgressionMilestone::TrainFeintLv26,
                "Nightside_DeathSchool",
            ));
        }
        None
    }

    /// Returns `Some(r)` only when `ratio` is a finite observed reading in `0.0..=1.0`.
    fn valid_vital_ratio(ratio: Option<f64>) -> Option<f64> {
        ratio.filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
    }

    /// Formats an optional vital ratio for telemetry rationales (`"75%"` vs `"unread"`).
    fn format_vital_pct(ratio: Option<f64>) -> String {
        match ratio {
            Some(v) => format!("{:.0}%", v * 100.0),
            None => String::from("unread"),
        }
    }

    /// Evaluates the full `ProgressionContext` and returns the highest-priority `ProgressionDecision`.
    pub fn evaluate(&self, ctx: &ProgressionContext) -> ProgressionDecision {
        let stage = Self::classify_stage(ctx);

        // Named tutorials can ask the player to act inside a duel.
        if ctx.tutorial_active {
            if let Some(prompt) = &ctx.tutorial_prompt_id {
                return ProgressionDecision {
                    stage,
                    action: ProgressionAction::CompleteTutorialPrompt {
                        prompt_id: prompt.clone(),
                    },
                    rationale: format!(
                        "Tutorial prompt '{prompt}' active; completing scripted step"
                    ),
                };
            }
        }
        // Ordinary dialogue can remain visible over an active planning hand.
        if ctx.in_combat {
            return ProgressionDecision {
                stage,
                action: ProgressionAction::ExecuteCombatTurn,
                rationale: String::from(
                    "Character is in active combat; delegating to battle engine",
                ),
            };
        }

        if ctx.dialogue_open {
            return ProgressionDecision {
                stage,
                action: ProgressionAction::AdvanceDialogue,
                rationale: String::from("Modal NPC dialogue open; advancing conversation"),
            };
        }

        // 3. Out-of-combat vitals check (potions first, Commons refill fallback).
        // Unread gauges (`None`) never falsely trigger recovery, while any observed low gauge does.
        let observed_hp = Self::valid_vital_ratio(ctx.health_ratio);
        let observed_mp = Self::valid_vital_ratio(ctx.mana_ratio);
        let both_vitals_read = observed_hp.is_some() && observed_mp.is_some();
        let vitals_low = observed_hp.is_some_and(|hp| hp < self.config.min_safe_health_ratio)
            || observed_mp.is_some_and(|mp| mp < self.config.min_safe_mana_ratio);
        if ctx.awaiting_owner_vitals || (vitals_low && ctx.awaiting_owner_potions) {
            return ProgressionDecision {
                stage,
                action: ProgressionAction::AwaitResourceEvidence,
                rationale: String::from(
                    "Waiting for this wizard's recovery readings after an owner change",
                ),
            };
        }
        if vitals_low {
            let hp_label = Self::format_vital_pct(observed_hp);
            let mp_label = Self::format_vital_pct(observed_mp);
            if ctx.potions_available > 0 {
                return ProgressionDecision {
                    stage,
                    action: ProgressionAction::ConsumePotion,
                    rationale: format!(
                        "Vitals low (hp={hp_label}, mana={mp_label}); consuming potion ({} left)",
                        ctx.potions_available
                    ),
                };
            }
            if !ctx.in_dungeon_instance {
                return ProgressionDecision {
                    stage,
                    action: ProgressionAction::DivertToCommonsRefill,
                    rationale: format!(
                        "Vitals low (hp={hp_label}, mana={mp_label}) with 0 potions; diverting to Commons refill"
                    ),
                };
            }
        }

        // 4. Inventory & Gold overflow detours (only outside dungeons and safe from mobs).
        if ctx.is_safe_from_mobs && !ctx.in_dungeon_instance {
            if ctx.backpack_max > 0 {
                let bag_ratio = f64::from(ctx.backpack_used) / f64::from(ctx.backpack_max);
                if bag_ratio >= self.config.backpack_cleanup_ratio {
                    return ProgressionDecision {
                        stage,
                        action: ProgressionAction::DivertToInventoryCleanup {
                            backpack_used: ctx.backpack_used,
                            backpack_max: ctx.backpack_max,
                        },
                        rationale: format!(
                            "Backpack {:.0}% full ({}/{}); diverting to quick-sell/Bazaar cleanup",
                            bag_ratio * 100.0,
                            ctx.backpack_used,
                            ctx.backpack_max
                        ),
                    };
                }
            }
            if ctx.max_gold > 0 {
                let gold_ratio = f64::from(ctx.current_gold) / f64::from(ctx.max_gold);
                if gold_ratio >= self.config.gold_sink_ratio {
                    return ProgressionDecision {
                        stage,
                        action: ProgressionAction::DivertToGoldSink {
                            current_gold: ctx.current_gold,
                            max_gold: ctx.max_gold,
                        },
                        rationale: format!(
                            "Gold {:.0}% of cap ({}/{}); diverting to Empower TC / pet snack sink",
                            gold_ratio * 100.0,
                            ctx.current_gold,
                            ctx.max_gold
                        ),
                    };
                }
            }
        }

        // 5. Safe-zone DeckProfileTag alignment (MobAoE vs BossFeint vs SchoolPrism).
        if ctx.is_safe_from_mobs {
            let desired_tag = Self::recommend_deck_tag(ctx);
            if ctx.active_deck_tag != desired_tag {
                return ProgressionDecision {
                    stage,
                    action: ProgressionAction::SwapDeckProfile {
                        from: ctx.active_deck_tag,
                        to: desired_tag,
                    },
                    rationale: format!(
                        "Safe zone: swapping deck profile {:?} -> {:?} for upcoming objective",
                        ctx.active_deck_tag, desired_tag
                    ),
                };
            }
        }

        // 6. Progression milestone detours (Feint, Sun Enchants, Olympus/Waterworks/Darkmoor).
        if self.config.enable_milestone_detours
            && ctx.is_safe_from_mobs
            && !ctx.in_dungeon_instance
            && !ctx.tutorial_active
        {
            if let Some((milestone, zone)) = Self::check_milestone(ctx) {
                return ProgressionDecision {
                    stage,
                    action: ProgressionAction::TakeMilestoneDetour {
                        milestone,
                        target_zone: String::from(zone),
                    },
                    rationale: format!(
                        "Level {} milestone {:?} unlocked; detouring to {}",
                        ctx.level, milestone, zone
                    ),
                };
            }
        }

        // 7. Active quest objective execution.
        if let Some(q) = &ctx.active_quest {
            let remaining = q.required_count.saturating_sub(q.current_count);
            return match q.archetype {
                QuestArchetype::UnresolvedInteraction => ProgressionDecision {
                    stage,
                    action: ProgressionAction::AwaitQuestEvidence,
                    rationale: format!("Awaiting interaction evidence for '{}'", q.quest_title),
                },
                QuestArchetype::InteractGather | QuestArchetype::DefeatCount | QuestArchetype::DefeatAndCollect if remaining == 0 => {
                    ProgressionDecision {
                        stage,
                        action: ProgressionAction::IdleAwaitQuest,
                        rationale: String::from(
                            "Awaiting an updated tracked objective after the displayed count was met",
                        ),
                    }
                }
                QuestArchetype::TalkToNpc
                | QuestArchetype::ExploreLandmark
                | QuestArchetype::InteractGather => ProgressionDecision {
                    stage,
                    action: ProgressionAction::NavigateAndInteract {
                        zone: q.target_zone.clone(),
                        target: q.target_entity_or_landmark.clone(),
                        archetype: q.archetype,
                    },
                    rationale: format!(
                        "Pursuing {:?} '{}' in '{}'",
                        q.archetype, q.target_entity_or_landmark, q.target_zone
                    ),
                },
                QuestArchetype::DefeatCount | QuestArchetype::DefeatAndCollect => {
                    // Owner 2026-12-03 rule: unread vitals may roam, never engage.
                    if !both_vitals_read {
                        return ProgressionDecision {
                            stage,
                            action: ProgressionAction::AwaitResourceEvidence,
                            rationale: format!(
                                "Health or mana gauge is unread; holding mob engagement for '{}' in '{}'",
                                q.world_target(),
                                q.target_zone
                            ),
                        };
                    }
                    let target = q.world_target();
                    ProgressionDecision {
                        stage,
                        action: ProgressionAction::EngageQuestMobs {
                            zone: q.target_zone.clone(),
                            target_mob: String::from(target),
                            remaining,
                        },
                        rationale: format!(
                            "Engaging '{}' in '{}' ({remaining} remaining)",
                            target, q.target_zone
                        ),
                    }
                }
                QuestArchetype::BossSigilInstance => {
                    // Owner 2026-12-03 rule: unread vitals may roam, never engage.
                    if !both_vitals_read {
                        return ProgressionDecision {
                            stage,
                            action: ProgressionAction::AwaitResourceEvidence,
                            rationale: format!(
                                "Health or mana gauge is unread; holding boss sigil entry '{}' in '{}'",
                                q.target_entity_or_landmark, q.target_zone
                            ),
                        };
                    }
                    ProgressionDecision {
                        stage,
                        action: ProgressionAction::EnterSigilInstance {
                            zone: q.target_zone.clone(),
                            target: q.target_entity_or_landmark.clone(),
                        },
                        rationale: format!(
                            "Entering boss sigil '{}' in '{}'",
                            q.target_entity_or_landmark, q.target_zone
                        ),
                    }
                }
            };
        }

        ProgressionDecision {
            stage,
            action: ProgressionAction::IdleAwaitQuest,
            rationale: String::from("No active quest or immediate maintenance needed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_owner_resources_gate_recovery_and_leave_active_duels_with_battle() {
        let supervisor = ProgressionSupervisor::default();
        let mut ctx = ProgressionContext {
            awaiting_owner_vitals: true,
            awaiting_owner_potions: true,
            ..Default::default()
        };
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::AwaitResourceEvidence
        );
        ctx.in_combat = true;
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::ExecuteCombatTurn
        );
        ctx.in_combat = false;
        ctx.awaiting_owner_vitals = false;
        let ordinary = ProgressionContext::default();
        assert_eq!(supervisor.evaluate(&ctx), supervisor.evaluate(&ordinary));
        ctx.health_ratio = Some(0.01);
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::AwaitResourceEvidence
        );
        ctx.awaiting_owner_potions = false;
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::ConsumePotion
        );
    }

    #[test]
    fn rescue_observation_waits_for_interaction_evidence_and_yields_to_active_combat() {
        let line = "Rescue Firebrand Orb in Dragonsage Hall";
        let fact = W101QuestFact::parse_tracker_line(line, line, true, None).unwrap();
        assert_eq!(
            Some(&fact),
            W101QuestFact::parse_from_text(line, line, true, None).as_ref()
        );
        assert_eq!(fact.target_entity_or_landmark, "Firebrand Orb");
        assert_eq!(fact.target_zone, "Dragonsage Hall");
        let mut ctx = ProgressionContext {
            active_quest: Some(fact),
            ..Default::default()
        };
        let supervisor = ProgressionSupervisor::default();
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::AwaitQuestEvidence
        );
        ctx.in_combat = true;
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::ExecuteCombatTurn
        );
        let known_anchor = W101QuestFact::parse_tracker_line(
            "Rescue",
            "Rescue Merle Ambrose in The Commons",
            true,
            None,
        )
        .unwrap();
        assert!(crate::quest_route_synthesizer::QuestRouteSynthesizer::new()
            .plan_route(&known_anchor, "COMMONS", None)
            .unwrap_err()
            .contains("interaction evidence"));
    }

    #[test]
    fn compound_quest_uses_the_opponent_for_engagement_across_saved_target_formats() {
        use crate::quest_objective_executor::{MobEngagementPolicy, QuestObjectiveExecutor};

        let line = "Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg";
        let mut fact =
            W101QuestFact::parse_tracker_line("Tracked quest", line, true, None).unwrap();
        assert_eq!(
            W101QuestFact::parse_from_text("Tracked quest", line, true, None).as_ref(),
            Some(&fact)
        );
        let enemy = "Detolli the Destroyer";
        for display in [
            "Detolli the Destroyer / Scorched Earth Charm",
            "Detolli the Destroyer and Collect Scorched Earth Charm",
            enemy,
        ] {
            fact.target_entity_or_landmark = String::from(display);
            let ctx = ProgressionContext {
                health_ratio: Some(1.0),
                mana_ratio: Some(1.0),
                active_quest: Some(fact.clone()),
                ..Default::default()
            };
            assert_eq!(
                ProgressionSupervisor::default().evaluate(&ctx).action,
                ProgressionAction::EngageQuestMobs {
                    target_mob: String::from(enemy),
                    zone: String::from("Forlorn Tayg"),
                    remaining: 1,
                }
            );
            let mut objective = QuestObjectiveExecutor::new(fact.clone());
            assert_eq!(
                objective.engagement_policy(true),
                MobEngagementPolicy::EngageTargetMob {
                    target_mob: String::from(enemy),
                    engagement_radius: 60.0,
                }
            );
            assert!(!objective.record_combat_victory(2));
            assert_eq!(objective.current_count(), 0);
        }
        let complete = W101QuestFact::parse_tracker_line(
            "Tracked quest",
            &format!("{line} (1 of 1)"),
            true,
            None,
        )
        .unwrap();
        assert!(QuestObjectiveExecutor::new(complete).is_satisfied());
    }

    #[test]
    fn harbor_object_goes_to_navigation_until_its_count_is_met() {
        let line = "Dump Imported Tuna Crates in Walruskberg Harbor";
        let fact = W101QuestFact::parse_tracker_line("Poisson Party", line, true, None).unwrap();
        assert_eq!(
            Some(&fact),
            W101QuestFact::parse_from_text("Poisson Party", line, true, None).as_ref()
        );
        let mut ctx = ProgressionContext {
            active_quest: Some(fact),
            ..Default::default()
        };
        let supervisor = ProgressionSupervisor::default();
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::NavigateAndInteract {
                zone: String::from("Walruskberg Harbor"),
                target: String::from("Imported Tuna Crates"),
                archetype: QuestArchetype::InteractGather,
            }
        );
        ctx.active_quest = W101QuestFact::parse_tracker_line(
            "Poisson Party",
            &format!("{line} (3 of 3)"),
            true,
            None,
        );
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::IdleAwaitQuest
        );
    }

    #[test]
    fn counted_battles_request_only_the_displayed_remaining_credit() {
        let supervisor = ProgressionSupervisor::default();
        for archetype in [
            QuestArchetype::DefeatCount,
            QuestArchetype::DefeatAndCollect,
        ] {
            let mut ctx = ProgressionContext {
                is_safe_from_mobs: false,
                health_ratio: Some(1.0),
                mana_ratio: Some(1.0),
                active_quest: Some(W101QuestFact {
                    quest_title: String::from("Tracked quest"),
                    is_mainline: true,
                    archetype,
                    target_entity_or_landmark: String::from("Lost Souls"),
                    target_zone: String::from("Unicorn Way"),
                    current_count: 1,
                    required_count: 3,
                    fallback_bearing_deg: None,
                }),
                ..Default::default()
            };
            assert!(matches!(
                supervisor.evaluate(&ctx).action,
                ProgressionAction::EngageQuestMobs { remaining: 2, .. }
            ));
            ctx.active_quest.as_mut().unwrap().current_count = 3;
            assert_eq!(
                supervisor.evaluate(&ctx).action,
                ProgressionAction::IdleAwaitQuest
            );
        }
    }

    #[test]
    fn dialogue_over_a_planning_hand_yields_until_combat_ends() {
        let supervisor = ProgressionSupervisor::default();
        let mut ctx = ProgressionContext {
            dialogue_open: true,
            in_combat: true,
            tutorial_active: true,
            health_ratio: Some(0.12),
            mana_ratio: Some(1.0),
            potions_available: 1,
            ..Default::default()
        };
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::ExecuteCombatTurn
        );
        ctx.in_combat = false;
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::AdvanceDialogue
        );
        ctx.dialogue_open = false;
        assert_eq!(
            supervisor.evaluate(&ctx).action,
            ProgressionAction::ConsumePotion
        );
    }

    #[test]
    fn test_priority_arbitration_from_tutorial_to_endgame() {
        let sup = ProgressionSupervisor::default();

        // 1. Tutorial prompt overrides everything
        let mut ctx = ProgressionContext {
            tutorial_active: true,
            tutorial_prompt_id: Some("click-radial-card".into()),
            in_combat: true,
            ..Default::default()
        };
        let d1 = sup.evaluate(&ctx);
        assert_eq!(d1.stage, ProgressionStage::Tutorial);
        assert!(matches!(
            d1.action,
            ProgressionAction::CompleteTutorialPrompt { .. }
        ));

        // 2. Active combat beats low health potion / inventory cleanup
        ctx.tutorial_active = false;
        ctx.health_ratio = Some(0.15);
        ctx.mana_ratio = Some(1.0);
        ctx.backpack_used = 78;
        let d2 = sup.evaluate(&ctx);
        assert_eq!(d2.action, ProgressionAction::ExecuteCombatTurn);

        // 3. Out of combat low health consumes potion (or diverts to Commons when 0 left)
        ctx.in_combat = false;
        ctx.potions_available = 1;
        assert_eq!(sup.evaluate(&ctx).action, ProgressionAction::ConsumePotion);
        ctx.potions_available = 0;
        assert_eq!(
            sup.evaluate(&ctx).action,
            ProgressionAction::DivertToCommonsRefill
        );

        // 4. Healthy, backpack >= 85% triggers inventory cleanup
        ctx.health_ratio = Some(1.0);
        assert!(matches!(
            sup.evaluate(&ctx).action,
            ProgressionAction::DivertToInventoryCleanup { .. }
        ));

        // 5. Boss quest swaps MobAoE -> BossFeint before entering sigil
        ctx.backpack_used = 10;
        ctx.level = 28;
        ctx.has_feint_trained = true;
        ctx.active_quest = Some(W101QuestFact {
            quest_title: "Foulgaze Tower".into(),
            is_mainline: true,
            archetype: QuestArchetype::BossSigilInstance,
            target_entity_or_landmark: "Foulgaze".into(),
            target_zone: "OldeTown".into(),
            current_count: 0,
            required_count: 1,
            fallback_bearing_deg: None,
        });
        assert_eq!(
            sup.evaluate(&ctx).action,
            ProgressionAction::SwapDeckProfile {
                from: DeckProfileTag::MobAoE,
                to: DeckProfileTag::BossFeint
            }
        );

        // 6. Once BossFeint is active, Lv52 without Gargantuan triggers milestone detour
        ctx.active_deck_tag = DeckProfileTag::BossFeint;
        ctx.level = 52;
        ctx.has_sky_iron_hasta = true;
        let d6 = sup.evaluate(&ctx);
        assert_eq!(d6.stage, ProgressionStage::Arc2CelestiaToKhrysalis);
        assert!(matches!(
            d6.action,
            ProgressionAction::TakeMilestoneDetour {
                milestone: ProgressionMilestone::TrainGargantuanLv50,
                ..
            }
        ));

        // 7. With milestone satisfied, enters Boss Sigil instance
        ctx.highest_sun_enchant_bonus = 225;
        assert!(matches!(
            sup.evaluate(&ctx).action,
            ProgressionAction::EnterSigilInstance { .. }
        ));
    }

    #[test]
    fn unread_vitals_hold_mob_and_sigil_engagement_while_allowing_safe_roaming() {
        let sup = ProgressionSupervisor::default();

        // Default struct & omitted JSON fields deserialize as None (never 1.0).
        let default_ctx = ProgressionContext::default();
        assert_eq!(default_ctx.health_ratio, None);
        assert_eq!(default_ctx.mana_ratio, None);
        let parsed: ProgressionContext = serde_json::from_str(r#"{"level":10}"#).expect("json");
        assert_eq!(parsed.health_ratio, None);
        assert_eq!(parsed.mana_ratio, None);

        // Mob engagement holds fail-closed when either or both gauges are unread or non-finite.
        let mob_quest = W101QuestFact {
            quest_title: "Defeat Lost Souls in Unicorn Way (0 of 3)".into(),
            is_mainline: true,
            archetype: QuestArchetype::DefeatCount,
            target_entity_or_landmark: "Lost Souls".into(),
            target_zone: "Unicorn Way".into(),
            current_count: 0,
            required_count: 3,
            fallback_bearing_deg: None,
        };
        for (hp, mp) in [
            (None, None),
            (Some(1.0), None),
            (None, Some(1.0)),
            (Some(f64::NAN), Some(1.0)),
            (Some(1.0), Some(-0.1)),
        ] {
            let ctx = ProgressionContext {
                level: 10,
                health_ratio: hp,
                mana_ratio: mp,
                active_quest: Some(mob_quest.clone()),
                ..Default::default()
            };
            assert_eq!(
                sup.evaluate(&ctx).action,
                ProgressionAction::AwaitResourceEvidence,
                "hp={hp:?}, mp={mp:?} must hold mob engagement"
            );
        }

        // Boss sigil entry holds fail-closed while vitals are unread.
        let sigil_ctx = ProgressionContext {
            level: 10,
            active_deck_tag: DeckProfileTag::BossFeint,
            health_ratio: Some(0.95),
            mana_ratio: None,
            active_quest: Some(W101QuestFact {
                quest_title: "Enter Haunted Tower".into(),
                is_mainline: true,
                archetype: QuestArchetype::BossSigilInstance,
                target_entity_or_landmark: "Harvest Lord".into(),
                target_zone: "Triton Avenue".into(),
                current_count: 0,
                required_count: 1,
                fallback_bearing_deg: None,
            }),
            ..Default::default()
        };
        assert_eq!(
            sup.evaluate(&sigil_ctx).action,
            ProgressionAction::AwaitResourceEvidence
        );

        // Safe roaming (TalkToNpc) remains allowed when vitals are unread.
        let talk_ctx = ProgressionContext {
            level: 10,
            health_ratio: None,
            mana_ratio: None,
            active_quest: Some(W101QuestFact {
                quest_title: "Talk to Merle Ambrose in The Commons".into(),
                is_mainline: true,
                archetype: QuestArchetype::TalkToNpc,
                target_entity_or_landmark: "Merle Ambrose".into(),
                target_zone: "The Commons".into(),
                current_count: 0,
                required_count: 1,
                fallback_bearing_deg: None,
            }),
            ..Default::default()
        };
        assert!(matches!(
            sup.evaluate(&talk_ctx).action,
            ProgressionAction::NavigateAndInteract {
                archetype: QuestArchetype::TalkToNpc,
                ..
            }
        ));

        // Once both gauges are read and healthy, engagement proceeds.
        let ready_ctx = ProgressionContext {
            level: 10,
            health_ratio: Some(0.95),
            mana_ratio: Some(0.85),
            active_quest: Some(mob_quest),
            ..Default::default()
        };
        assert!(matches!(
            sup.evaluate(&ready_ctx).action,
            ProgressionAction::EngageQuestMobs { .. }
        ));
    }

    #[test]
    fn a_request_that_omits_safety_is_not_treated_as_safe() {
        let parse = |json: &str| -> ProgressionContext { serde_json::from_str(json).expect("ctx") };
        let omitted = parse(r#"{"level":55,"backpack_used":79,"backpack_max":80}"#);
        assert!(!omitted.is_safe_from_mobs);
        assert_eq!(
            ProgressionSupervisor::default().evaluate(&omitted).action,
            ProgressionAction::IdleAwaitQuest
        );
        let stated = parse(r#"{"level":55,"backpack_used":79,"is_safe_from_mobs":true}"#);
        assert!(matches!(
            ProgressionSupervisor::default().evaluate(&stated).action,
            ProgressionAction::DivertToInventoryCleanup { .. }
        ));
    }
}
