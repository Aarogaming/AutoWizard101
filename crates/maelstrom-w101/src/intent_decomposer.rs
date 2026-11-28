//! `intent_decomposer`: High-level intent decomposition gated by `WizardProfile` qualifications.
//!
//! Translates high-level goals (e.g. `GoalIntent::CollectAmber`) into unlocked,
//! profile-qualified `PrimitiveCommand` sequences.

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::primitives::{InteractFilter, PathTarget, PrimitiveCommand};

use crate::bazaar_and_crafting_orchestrator::CrafterRank;
use crate::combat_turn_evaluator::{MagicSchool, SpellementPath};
use maelstrom_core::goap::DeckProfileTag;

/// Wizard qualification profile gating which farming/crafting tiers are unlocked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardProfile {
    pub level: u32,
    pub school: MagicSchool,
    pub crafting_rank: CrafterRank,
    pub has_tartarus_unlocked: bool,
    pub has_olympus_unlocked: bool,
    pub has_marleybone_unlocked: bool,
    pub has_red_barn_farm: bool,
}

impl Default for WizardProfile {
    fn default() -> Self {
        Self {
            level: 30,
            school: MagicSchool::Fire,
            crafting_rank: CrafterRank::Novice,
            has_tartarus_unlocked: false,
            has_olympus_unlocked: false,
            has_marleybone_unlocked: true,
            has_red_barn_farm: false,
        }
    }
}

/// High-level player intents that Maelstrom decomposes into `PrimitiveCommand`s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoalIntent {
    CollectAmber,
    Custom(String),
}

/// Qualified tier selected for `CollectAmber`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AmberFarmTier {
    CronusTartarus,
    GladiatorOlympus,
    MarleyboneReagentTransmute,
}

/// Decomposed execution plan produced from a `GoalIntent` + `WizardProfile`.
#[derive(Debug, Clone, PartialEq)]
pub struct DecomposedIntentPlan {
    pub selected_tier: AmberFarmTier,
    pub commands: Vec<PrimitiveCommand>,
}

/// Activity focus controlling spellement upgrade & deck-building priorities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpellActivityMode {
    #[default]
    Questing,
    Farming,
}

/// Ordered spellement or Amber-crafted spell target with path & drop metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellementUpgradeTarget {
    pub school: MagicSchool,
    pub spell_name: String,
    pub recommended_path: SpellementPath,
    pub mode: SpellActivityMode,
    pub priority_rank: u8,
    pub amber_craftable: bool,
    pub amber_cost: u32,
    pub drop_sources: Vec<String>,
    pub rationale: String,
}

/// Combined Amber gathering, crafting targets, and Fire/Life spellement upgrade priorities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AmberSpellementPlan {
    pub selected_amber_tier: AmberFarmTier,
    pub amber_routes_and_cards: Vec<String>,
    pub fire_life_dual_synergy: Vec<String>,
    pub prioritized_spellements: Vec<SpellementUpgradeTarget>,
    pub recommended_deck_tag: DeckProfileTag,
}

/// Decomposes high-level intents into profile-qualified `PrimitiveCommand`s.
pub struct IntentDecomposer;

impl IntentDecomposer {
    /// Decomposes any `GoalIntent`. Only `CollectAmber` has a written, profile-gated decomposition;
    /// every other intent returns no commands (fail closed) until one is written and reviewed.
    pub fn decompose(intent: &GoalIntent, profile: &WizardProfile) -> Vec<PrimitiveCommand> {
        match intent {
            GoalIntent::CollectAmber => Self::decompose_amber(profile).commands,
            GoalIntent::Custom(_) => Vec::new(),
        }
    }

    /// Decomposes `GoalIntent::CollectAmber` using `profile` qualifications.
    pub fn decompose_amber(profile: &WizardProfile) -> DecomposedIntentPlan {
        let mut commands = Vec::new();

        let selected_tier = if profile.level >= 90 && profile.has_tartarus_unlocked {
            commands.push(PrimitiveCommand::SoftPath(PathTarget::Zone(
                "Tartarus".into(),
            )));
            commands.push(PrimitiveCommand::Interact(InteractFilter::Contains(
                "Cronus".into(),
            )));
            commands.push(PrimitiveCommand::RunCard("amber_cronus".into()));
            AmberFarmTier::CronusTartarus
        } else if profile.level >= 30 && profile.has_olympus_unlocked {
            commands.push(PrimitiveCommand::SoftPath(PathTarget::Zone(
                "Mount Olympus".into(),
            )));
            commands.push(PrimitiveCommand::Interact(InteractFilter::Contains(
                "Gladiator".into(),
            )));
            commands.push(PrimitiveCommand::RunCard("amber_olympus".into()));
            AmberFarmTier::GladiatorOlympus
        } else {
            commands.push(PrimitiveCommand::SoftPath(PathTarget::Zone(
                "Marleybone".into(),
            )));
            commands.push(PrimitiveCommand::RunCard("amber_marleybone".into()));
            commands.push(PrimitiveCommand::RunCard("transmute_amber".into()));
            AmberFarmTier::MarleyboneReagentTransmute
        };

        if profile.has_red_barn_farm {
            commands.push(PrimitiveCommand::RunCard("garden_king_parsley".into()));
        }

        DecomposedIntentPlan {
            selected_tier,
            commands,
        }
    }

    /// Produces ordered Fire/Life Amber gathering & Spellement (`PathA` PvE vs `PathB` utility)
    /// priorities tailored for either `Questing` (Arc 1-4 / Polaris+) or `Farming` (`MobAoE` clears).
    pub fn plan_fire_life_amber_and_spellements(
        profile: &WizardProfile,
        mode: SpellActivityMode,
        dual_fire_life: bool,
    ) -> AmberSpellementPlan {
        let amber_farm_plan = Self::decompose_amber(profile);
        let mut targets = Vec::new();
        let include_fire = dual_fire_life
            || profile.school == MagicSchool::Fire
            || profile.school != MagicSchool::Life;
        let include_life = dual_fire_life || profile.school == MagicSchool::Life;

        if include_life {
            targets.push(SpellementUpgradeTarget {
                school: MagicSchool::Life,
                spell_name: "Ratatoskr's Spin".into(),
                recommended_path: SpellementPath::PathA,
                mode,
                priority_rank: 1,
                amber_craftable: true,
                amber_cost: 25,
                drop_sources: alloc::vec![
                    "Cronus (Tartarus)".into(),
                    "Gladiator Dimachaerus (Aquila)".into(),
                    "King Parsley Garden Harvest".into(),
                    "Grizzleheim Lore Spellements".into(),
                ],
                rationale: "PathA 4-pip Life AoE enabling Turn 1-2 quest and farming sweeps".into(),
            });
            targets.push(SpellementUpgradeTarget {
                school: MagicSchool::Life,
                spell_name: "Pigsie".into(),
                recommended_path: SpellementPath::PathA,
                mode,
                priority_rank: if mode == SpellActivityMode::Questing {
                    2
                } else {
                    4
                },
                amber_craftable: true,
                amber_cost: 25,
                drop_sources: alloc::vec![
                    "Cronus (Tartarus)".into(),
                    "Gladiator Dimachaerus (Aquila)".into(),
                    "Wysteria Lore Spellements".into(),
                ],
                rationale:
                    "PathA 4-pip AoE group heal sustaining Fire+Life boss and cheating encounters"
                        .into(),
            });
            targets.push(SpellementUpgradeTarget {
                school: MagicSchool::Life,
                spell_name: "Forest Lord".into(),
                recommended_path: SpellementPath::PathA,
                mode,
                priority_rank: if mode == SpellActivityMode::Questing {
                    3
                } else {
                    2
                },
                amber_craftable: false,
                amber_cost: 0,
                drop_sources: alloc::vec![
                    "Arc 2 Celestia-Khrysalis Bosses".into(),
                    "Ravenwood Rank 7 Spellements".into(),
                ],
                rationale: "PathA prioritizes upfront PvE AoE damage over PathB utility".into(),
            });
            targets.push(SpellementUpgradeTarget {
                school: MagicSchool::Life,
                spell_name: "Leprechaun".into(),
                recommended_path: SpellementPath::PathA,
                mode,
                priority_rank: 5,
                amber_craftable: false,
                amber_cost: 0,
                drop_sources: alloc::vec!["Wizard City / Krokotopia Spellement Chests".into()],
                rationale: "PathA single-target efficiency for cleanups or trap-forbidding bosses"
                    .into(),
            });
        }

        if include_fire {
            targets.push(SpellementUpgradeTarget {
                school: MagicSchool::Fire,
                spell_name: "Meteor Strike".into(),
                recommended_path: SpellementPath::PathA,
                mode,
                priority_rank: if mode == SpellActivityMode::Farming {
                    1
                } else {
                    2
                },
                amber_craftable: false,
                amber_cost: 0,
                drop_sources: alloc::vec![
                    "Wizard City / Marleybone Rank 4 Spellements".into(),
                    "Krokotopia Boss Rematches".into(),
                ],
                rationale: "PathA 4-pip AoE maximizes Turn 1-2 Cronus, Gladiator, and mob-farming throughput".into(),
            });
            targets.push(SpellementUpgradeTarget {
                school: MagicSchool::Fire,
                spell_name: "Fire Dragon".into(),
                recommended_path: SpellementPath::PathA,
                mode,
                priority_rank: if mode == SpellActivityMode::Questing {
                    1
                } else {
                    2
                },
                amber_craftable: false,
                amber_cost: 0,
                drop_sources: alloc::vec![
                    "Dragonspyre / Celestia Rank 7 Spellements".into(),
                    "Arc 2 Gold Key / Portal Chests".into(),
                ],
                rationale:
                    "PathA maximizes upfront+DoT PvE AoE kill reliability in Polaris+ questing"
                        .into(),
            });
            targets.push(SpellementUpgradeTarget {
                school: MagicSchool::Fire,
                spell_name: "Hephaestus".into(),
                recommended_path: SpellementPath::PathA,
                mode,
                priority_rank: 3,
                amber_craftable: true,
                amber_cost: 25,
                drop_sources: alloc::vec![
                    "Cronus (Tartarus)".into(),
                    "Gladiator Dimachaerus (Aquila)".into(),
                    "King Parsley Garden Harvest".into(),
                ],
                rationale: "PathA Amber-crafted 4-pip Fire hit preserving high single-target tempo"
                    .into(),
            });
            targets.push(SpellementUpgradeTarget {
                school: MagicSchool::Fire,
                spell_name: "Brimstone Revenant".into(),
                recommended_path: SpellementPath::PathA,
                mode,
                priority_rank: 4,
                amber_craftable: true,
                amber_cost: 25,
                drop_sources: alloc::vec![
                    "Cronus (Tartarus)".into(),
                    "Lore / Wysteria Craft Card Station".into(),
                ],
                rationale: "PathA 4-pip trap-follow-up Fire hit; reserve PathB only for PvP gambits".into(),
            });
        }

        targets.sort_by_key(|t| t.priority_rank);

        let mut fire_life_dual_synergy = Vec::new();
        if dual_fire_life {
            fire_life_dual_synergy.push(
                "Turn 1 (Life): Cast Elemental Blade on Fire or 4-pip Ratatoskr's Spin (PathA) to sweep adds; use Pigsie (PathA) under boss cheat pressure."
                    .into(),
            );
            fire_life_dual_synergy.push(
                "Turn 1-2 (Fire): Pair Epic/Colossal + Meteor Strike (Farming) or Fire Dragon / Raging Bull (Polaris Questing) + Feint when traps are allowed."
                    .into(),
            );
            fire_life_dual_synergy.push(
                "Amber Priority: Spend first 25 Amber on Life's Ratatoskr's Spin before Pigsie/Hephaestus; pair King Parsley plot ticks with Cronus/Gladiator one-round repeats."
                    .into(),
            );
        } else {
            fire_life_dual_synergy.push(
                "Solo PvE Path Priority: Upgrade PathA tiers first for Farming speed (Meteor Strike / Ratatoskr's Spin) and Questing AoE clears (Fire Dragon / Forest Lord); keep PathB for PvP/gambits."
                    .into(),
            );
        }

        let recommended_deck_tag = match (mode, profile.school) {
            (SpellActivityMode::Farming, _) => DeckProfileTag::MobAoE,
            (SpellActivityMode::Questing, MagicSchool::Life) if dual_fire_life => {
                DeckProfileTag::HealSupport
            }
            (SpellActivityMode::Questing, _) => DeckProfileTag::BossFeint,
        };

        let amber_routes_and_cards = amber_farm_plan
            .commands
            .iter()
            .map(|c| alloc::format!("{c:?}"))
            .collect();

        AmberSpellementPlan {
            selected_amber_tier: amber_farm_plan.selected_tier,
            amber_routes_and_cards,
            fire_life_dual_synergy,
            prioritized_spellements: targets,
            recommended_deck_tag,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decompose_routes_amber_and_fails_closed_for_unwritten_intents() {
        let profile = WizardProfile::default();
        assert_eq!(
            IntentDecomposer::decompose(&GoalIntent::CollectAmber, &profile),
            IntentDecomposer::decompose_amber(&profile).commands
        );
        assert!(
            IntentDecomposer::decompose(&GoalIntent::Custom("combat-farm".into()), &profile)
                .is_empty()
        );
    }

    #[test]
    fn test_amber_intent_gates_by_wizard_profile() {
        // 1. Low-level Marleybone profile
        let mb_profile = WizardProfile::default();
        let p1 = IntentDecomposer::decompose_amber(&mb_profile);
        assert_eq!(p1.selected_tier, AmberFarmTier::MarleyboneReagentTransmute);
        assert!(p1
            .commands
            .contains(&PrimitiveCommand::RunCard("transmute_amber".into())));

        // 2. Olympus unlocked (Lv 50)
        let oly_profile = WizardProfile {
            level: 50,
            has_olympus_unlocked: true,
            ..Default::default()
        };
        let p2 = IntentDecomposer::decompose_amber(&oly_profile);
        assert_eq!(p2.selected_tier, AmberFarmTier::GladiatorOlympus);

        // 3. Tartarus unlocked (Lv 90+) + Red Barn Farm
        let tart_profile = WizardProfile {
            level: 100,
            has_tartarus_unlocked: true,
            has_olympus_unlocked: true,
            has_red_barn_farm: true,
            ..Default::default()
        };
        let p3 = IntentDecomposer::decompose_amber(&tart_profile);
        assert_eq!(p3.selected_tier, AmberFarmTier::CronusTartarus);
        assert!(p3
            .commands
            .contains(&PrimitiveCommand::RunCard("garden_king_parsley".into())));
    }

    #[test]
    fn fire_life_amber_and_spellement_planner_orders_path_a_targets_for_quest_and_farm() {
        let fire_polaris = WizardProfile {
            level: 110,
            school: MagicSchool::Fire,
            crafting_rank: CrafterRank::Visionary,
            has_tartarus_unlocked: true,
            has_olympus_unlocked: true,
            has_marleybone_unlocked: true,
            has_red_barn_farm: true,
        };

        let farm_plan = IntentDecomposer::plan_fire_life_amber_and_spellements(
            &fire_polaris,
            SpellActivityMode::Farming,
            true,
        );
        assert_eq!(farm_plan.selected_amber_tier, AmberFarmTier::CronusTartarus);
        assert_eq!(farm_plan.recommended_deck_tag, DeckProfileTag::MobAoE);
        assert!(farm_plan
            .prioritized_spellements
            .iter()
            .all(|s| s.recommended_path == SpellementPath::PathA));
        assert!(farm_plan
            .prioritized_spellements
            .iter()
            .take(2)
            .any(|s| s.spell_name == "Ratatoskr's Spin" && s.amber_cost == 25));
        assert!(farm_plan
            .prioritized_spellements
            .iter()
            .take(2)
            .any(|s| s.spell_name == "Meteor Strike"));

        let life_polaris = WizardProfile {
            level: 110,
            school: MagicSchool::Life,
            ..fire_polaris
        };
        let quest_plan = IntentDecomposer::plan_fire_life_amber_and_spellements(
            &life_polaris,
            SpellActivityMode::Questing,
            true,
        );
        assert_eq!(quest_plan.recommended_deck_tag, DeckProfileTag::HealSupport);
        assert!(quest_plan
            .prioritized_spellements
            .iter()
            .any(|s| s.spell_name == "Pigsie" && s.priority_rank <= 2));
    }
}
