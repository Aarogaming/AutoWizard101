//! `combat_deck_builder`: Lean, brick-proof Wizard101 combat deck synthesizer and tweaker.
//!
//! Builds and tweaks in-duel `DeckProfile`s (blades, feints, enchants, AoEs)
//! distinct from Maelstrom's automation `SpellbookFolio` job-card deck.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.deck.build",
        inputs: &["unlocked-spells", "deck-profile"],
        outputs: &["deck-plan", "deck-diff"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::goap::DeckProfileTag;

use crate::combat_turn_evaluator::{MagicSchool, SpellCardType};
use crate::deck_profile_manager::{
    starter_boss_feint_profile, starter_mob_aoe_profile, starter_school_prism_profile,
    DeckCardEntry, DeckProfile,
};
use crate::intent_decomposer::{SpellActivityMode, WizardProfile};

/// An unlocked spell available in the wizard's spellbook for deck synthesis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpellInventoryEntry {
    pub name: String,
    pub school: MagicSchool,
    pub card_type: SpellCardType,
    pub pip_cost: u32,
    pub base_damage: f64,
    pub buff_percentage: f64,
    pub heal_amount: f64,
    #[serde(default = "default_max_copies")]
    pub max_copies: u32,
}

fn default_max_copies() -> u32 {
    4
}

/// Minimal edit operation to transform `current_deck` into `target_deck`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeckDiffOp {
    RemoveCard { name: String, copies: u32 },
    AddCard { entry: DeckCardEntry },
}

/// Complete deck synthesis and sync plan returned by `CombatDeckBuilder::synthesize_from_unlocked`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckBuildPlan {
    pub target_deck: DeckProfile,
    pub diff_ops: Vec<DeckDiffOp>,
    pub warnings: Vec<String>,
}

/// Synthesizes and tweaks in-duel Wizard101 `DeckProfile`s.
pub struct CombatDeckBuilder;

impl CombatDeckBuilder {
    /// Builds a lean combat `DeckProfile` tailored to `profile` (school + level) and `tag`,
    /// defaulting to questing balance at higher levels.
    pub fn build_for(profile: &WizardProfile, tag: DeckProfileTag) -> DeckProfile {
        Self::build_for_mode(profile, tag, SpellActivityMode::Questing)
    }

    /// Builds a lean combat `DeckProfile` tailored to `profile`, `tag`, and `mode` (`Questing` vs `Farming`),
    /// giving Fire and Life explicit PathA AoE/farming staples (`Meteor Strike`, `Fire Dragon`,
    /// `Raging Bull`, `Ratatoskr's Spin`, `Forest Lord`, `Pigsie`) once level gates are met.
    pub fn build_for_mode(
        profile: &WizardProfile,
        tag: DeckProfileTag,
        mode: SpellActivityMode,
    ) -> DeckProfile {
        let mut deck = match tag {
            DeckProfileTag::MobAoE => starter_mob_aoe_profile(profile.school),
            DeckProfileTag::BossFeint => starter_boss_feint_profile(profile.school),
            DeckProfileTag::SchoolPrism | DeckProfileTag::HealSupport => {
                starter_school_prism_profile(profile.school)
            }
        };
        deck.name = alloc::format!(
            "{} Lv{} {:?}",
            school_label(profile.school),
            profile.level,
            tag
        );

        if profile.school == MagicSchool::Fire {
            if profile.level >= 22 {
                deck.main_deck.clear();
                deck.main_deck.push(
                    DeckCardEntry::new(
                        "Fire Blade",
                        MagicSchool::Fire,
                        SpellCardType::BladeSelf,
                        2,
                        0,
                    )
                    .with_buff(0.35),
                );
                if mode == SpellActivityMode::Farming || tag == DeckProfileTag::MobAoE {
                    deck.main_deck.push(
                        DeckCardEntry::new(
                            "Meteor Strike",
                            MagicSchool::Fire,
                            SpellCardType::DamageAoE,
                            2,
                            4,
                        )
                        .with_damage(310.0),
                    );
                }
                if profile.level >= 48
                    && (mode == SpellActivityMode::Questing || tag == DeckProfileTag::BossFeint)
                {
                    deck.main_deck.push(
                        DeckCardEntry::new(
                            "Fire Dragon",
                            MagicSchool::Fire,
                            SpellCardType::DamageAoE,
                            if tag == DeckProfileTag::BossFeint {
                                2
                            } else {
                                1
                            },
                            7,
                        )
                        .with_damage(540.0),
                    );
                }
                if profile.level >= 108 && mode == SpellActivityMode::Questing {
                    deck.main_deck.push(
                        DeckCardEntry::new(
                            "Raging Bull",
                            MagicSchool::Fire,
                            SpellCardType::DamageAoE,
                            1,
                            6,
                        )
                        .with_damage(775.0),
                    );
                }
                if tag == DeckProfileTag::SchoolPrism {
                    deck.main_deck.push(
                        DeckCardEntry::new(
                            "Fire Prism",
                            MagicSchool::Fire,
                            SpellCardType::TrapEnemy,
                            2,
                            0,
                        )
                        .with_buff(0.0),
                    );
                }
            }
        } else if profile.school == MagicSchool::Life && profile.level >= 16 {
            deck.main_deck.clear();
            deck.main_deck.push(
                DeckCardEntry::new(
                    "Lifeblade",
                    MagicSchool::Life,
                    SpellCardType::BladeSelf,
                    2,
                    0,
                )
                .with_buff(0.35),
            );
            if mode == SpellActivityMode::Farming || profile.level < 48 {
                deck.main_deck.push(
                    DeckCardEntry::new(
                        "Ratatoskr's Spin",
                        MagicSchool::Life,
                        SpellCardType::DamageAoE,
                        2,
                        4,
                    )
                    .with_damage(340.0),
                );
            }
            if profile.level >= 48
                && (mode == SpellActivityMode::Questing || tag != DeckProfileTag::MobAoE)
            {
                deck.main_deck.push(
                    DeckCardEntry::new(
                        "Forest Lord",
                        MagicSchool::Life,
                        SpellCardType::DamageAoE,
                        2,
                        7,
                    )
                    .with_damage(540.0),
                );
            }
            if tag == DeckProfileTag::HealSupport || mode == SpellActivityMode::Questing {
                deck.main_deck.push(
                    DeckCardEntry::new("Pigsie", MagicSchool::Life, SpellCardType::HealSelf, 1, 4)
                        .with_heal(525.0),
                );
                if tag == DeckProfileTag::HealSupport {
                    deck.main_deck.push(
                        DeckCardEntry::new(
                            "Satyr",
                            MagicSchool::Life,
                            SpellCardType::HealSelf,
                            1,
                            4,
                        )
                        .with_heal(860.0),
                    );
                }
            }
            if tag == DeckProfileTag::SchoolPrism {
                deck.main_deck.push(
                    DeckCardEntry::new(
                        "Life Prism",
                        MagicSchool::Life,
                        SpellCardType::TrapEnemy,
                        2,
                        0,
                    )
                    .with_buff(0.0),
                );
            }
        } else if let Some((blade_name, prism_name, fast_aoe, seven_pip_aoe, endgame_aoe)) =
            five_school_aoe_kit(profile.school, profile.level)
        {
            deck.main_deck.clear();
            deck.main_deck.push(
                DeckCardEntry::new(blade_name, profile.school, SpellCardType::BladeSelf, 2, 0)
                    .with_buff(0.35),
            );
            if mode == SpellActivityMode::Farming || seven_pip_aoe.is_none() {
                deck.main_deck.push(
                    DeckCardEntry::new(
                        fast_aoe.0,
                        profile.school,
                        SpellCardType::DamageAoE,
                        2,
                        fast_aoe.1,
                    )
                    .with_damage(fast_aoe.2),
                );
            }
            if let Some((hit7_name, hit7_pips, hit7_dmg)) = seven_pip_aoe {
                if mode == SpellActivityMode::Questing || tag == DeckProfileTag::BossFeint {
                    deck.main_deck.push(
                        DeckCardEntry::new(
                            hit7_name,
                            profile.school,
                            SpellCardType::DamageAoE,
                            if tag == DeckProfileTag::BossFeint {
                                2
                            } else {
                                1
                            },
                            hit7_pips,
                        )
                        .with_damage(hit7_dmg),
                    );
                }
            }
            if let Some((end_name, end_pips, end_dmg)) = endgame_aoe {
                if mode == SpellActivityMode::Questing {
                    deck.main_deck.push(
                        DeckCardEntry::new(
                            end_name,
                            profile.school,
                            SpellCardType::DamageAoE,
                            1,
                            end_pips,
                        )
                        .with_damage(end_dmg),
                    );
                }
            }
            if tag == DeckProfileTag::SchoolPrism {
                deck.main_deck.push(
                    DeckCardEntry::new(prism_name, profile.school, SpellCardType::TrapEnemy, 2, 0)
                        .with_buff(0.0),
                );
            }
        } else if profile.school != MagicSchool::Fire {
            // Replace starter Fire-named spells when building for another school
            let (blade_name, hit_name, hit_dmg, hit_pips) =
                school_defaults(profile.school, profile.level);
            for entry in &mut deck.main_deck {
                match entry.card_type {
                    SpellCardType::BladeSelf => entry.name = String::from(blade_name),
                    SpellCardType::DamageSingle => {
                        entry.name = String::from(hit_name);
                        entry.base_damage = hit_dmg;
                        entry.pip_cost = hit_pips;
                    }
                    _ => {}
                }
            }
        }

        // Level-gated progression staples: Sun damage enchant (Lv 50+) & Feint (Lv 26+)
        if profile.level >= 50 {
            let (ench_name, ench_dmg) = if profile.level >= 110 {
                ("Epic", 300.0)
            } else if profile.level >= 64 {
                ("Colossal", 275.0)
            } else {
                ("Gargantuan", 225.0)
            };
            deck.main_deck.push(
                DeckCardEntry::new(
                    ench_name,
                    MagicSchool::Sun,
                    SpellCardType::EnchantDamage,
                    2,
                    0,
                )
                .with_damage(ench_dmg),
            );
        }
        if tag == DeckProfileTag::BossFeint && profile.level >= 26 {
            deck.main_deck.push(
                DeckCardEntry::new("Feint", MagicSchool::Death, SpellCardType::TrapEnemy, 2, 1)
                    .with_buff(0.70),
            );
        }

        deck
    }

    /// Synthesizes a lean, brick-proof `DeckProfile` from the wizard's unlocked spells and
    /// computes the minimal removal-first `DeckDiffOp`s relative to `current_deck`.
    pub fn synthesize_from_unlocked(
        profile: &WizardProfile,
        tag: DeckProfileTag,
        unlocked: &[SpellInventoryEntry],
        current_deck: &[DeckCardEntry],
    ) -> DeckBuildPlan {
        if unlocked.is_empty() {
            let target = Self::build_for(profile, tag);
            let diff_ops = Self::plan_deck_diff(current_deck, &target.main_deck);
            return DeckBuildPlan {
                target_deck: target,
                diff_ops,
                warnings: alloc::vec![String::from(
                    "No unlocked spells supplied; used school/level defaults"
                )],
            };
        }

        let mut target = DeckProfile::new(
            tag,
            alloc::format!(
                "{} Lv{} {:?}",
                school_label(profile.school),
                profile.level,
                tag
            ),
            profile.school,
        );
        let mut warnings = Vec::new();

        let mut aoes: Vec<&SpellInventoryEntry> = unlocked
            .iter()
            .filter(|s| s.card_type == SpellCardType::DamageAoE)
            .collect();
        aoes.sort_by(|a, b| {
            b.base_damage
                .partial_cmp(&a.base_damage)
                .unwrap_or(core::cmp::Ordering::Equal)
        });

        let mut singles: Vec<&SpellInventoryEntry> = unlocked
            .iter()
            .filter(|s| {
                s.card_type == SpellCardType::DamageSingle
                    || s.card_type == SpellCardType::DamageOverTime
            })
            .collect();
        singles.sort_by(|a, b| {
            b.base_damage
                .partial_cmp(&a.base_damage)
                .unwrap_or(core::cmp::Ordering::Equal)
        });

        let mut blades: Vec<&SpellInventoryEntry> = unlocked
            .iter()
            .filter(|s| s.card_type == SpellCardType::BladeSelf)
            .collect();
        blades.sort_by(|a, b| {
            b.buff_percentage
                .partial_cmp(&a.buff_percentage)
                .unwrap_or(core::cmp::Ordering::Equal)
        });

        let mut traps: Vec<&SpellInventoryEntry> = unlocked
            .iter()
            .filter(|s| s.card_type == SpellCardType::TrapEnemy)
            .collect();
        traps.sort_by(|a, b| {
            b.buff_percentage
                .partial_cmp(&a.buff_percentage)
                .unwrap_or(core::cmp::Ordering::Equal)
        });

        let mut enchants: Vec<&SpellInventoryEntry> = unlocked
            .iter()
            .filter(|s| s.card_type == SpellCardType::EnchantDamage)
            .collect();
        enchants.sort_by(|a, b| {
            b.base_damage
                .partial_cmp(&a.base_damage)
                .unwrap_or(core::cmp::Ordering::Equal)
        });

        let mut heals: Vec<&SpellInventoryEntry> = unlocked
            .iter()
            .filter(|s| s.card_type == SpellCardType::HealSelf)
            .collect();
        heals.sort_by(|a, b| {
            b.heal_amount
                .partial_cmp(&a.heal_amount)
                .unwrap_or(core::cmp::Ordering::Equal)
        });

        let push_capped = |deck: &mut DeckProfile, s: &SpellInventoryEntry, desired: u32| {
            let copies = desired.min(s.max_copies.max(1));
            if copies == 0 {
                return;
            }
            deck.main_deck.push(
                DeckCardEntry::new(s.name.clone(), s.school, s.card_type, copies, s.pip_cost)
                    .with_damage(s.base_damage)
                    .with_buff(s.buff_percentage)
                    .with_heal(s.heal_amount),
            );
        };

        match tag {
            DeckProfileTag::MobAoE => {
                if let Some(aoe) = aoes.first() {
                    push_capped(&mut target, aoe, 2);
                } else {
                    warnings.push(String::from(
                        "No AoE unlocked; falling back to single-target hits",
                    ));
                }
                if let Some(hit) = singles.first() {
                    push_capped(&mut target, hit, if aoes.is_empty() { 3 } else { 1 });
                }
                for blade in blades.iter().take(2) {
                    push_capped(&mut target, blade, 2);
                }
                if let Some(ench) = enchants.first() {
                    push_capped(&mut target, ench, 2);
                }
            }
            DeckProfileTag::BossFeint | DeckProfileTag::SchoolPrism => {
                if let Some(hit) = singles.first() {
                    push_capped(&mut target, hit, 2);
                }
                if let Some(aoe) = aoes.first() {
                    push_capped(&mut target, aoe, 1);
                }
                for blade in blades.iter().take(2) {
                    push_capped(&mut target, blade, 2);
                }
                for trap in traps.iter().take(2) {
                    push_capped(&mut target, trap, 2);
                }
                if let Some(ench) = enchants.first() {
                    push_capped(&mut target, ench, 2);
                }
                if let Some(heal) = heals.first() {
                    push_capped(&mut target, heal, 1);
                }
            }
            DeckProfileTag::HealSupport => {
                for heal in heals.iter().take(2) {
                    push_capped(&mut target, heal, 2);
                }
                for blade in blades.iter().take(2) {
                    push_capped(&mut target, blade, 2);
                }
                if let Some(hit) = aoes.first().or_else(|| singles.first()) {
                    push_capped(&mut target, hit, 2);
                }
            }
        }

        if !target.main_deck.iter().any(|c| {
            matches!(
                c.card_type,
                SpellCardType::DamageSingle
                    | SpellCardType::DamageAoE
                    | SpellCardType::DamageOverTime
            )
        }) {
            warnings.push(String::from("Synthesized deck has no damage spells"));
        }

        let diff_ops = Self::plan_deck_diff(current_deck, &target.main_deck);
        DeckBuildPlan {
            target_deck: target,
            diff_ops,
            warnings,
        }
    }

    /// Computes minimal removal-first diff operations to sync `current` to `target`.
    pub fn plan_deck_diff(current: &[DeckCardEntry], target: &[DeckCardEntry]) -> Vec<DeckDiffOp> {
        let mut ops = Vec::new();
        for cur in current {
            let desired = target
                .iter()
                .filter(|t| t.name.eq_ignore_ascii_case(&cur.name))
                .map(|t| t.copies)
                .sum::<u32>();
            if cur.copies > desired {
                ops.push(DeckDiffOp::RemoveCard {
                    name: cur.name.clone(),
                    copies: cur.copies - desired,
                });
            }
        }
        for tgt in target {
            let existing = current
                .iter()
                .filter(|c| c.name.eq_ignore_ascii_case(&tgt.name))
                .map(|c| c.copies)
                .sum::<u32>();
            if tgt.copies > existing {
                let mut add = tgt.clone();
                add.copies = tgt.copies - existing;
                ops.push(DeckDiffOp::AddCard { entry: add });
            }
        }
        ops
    }

    /// Adds copies of a spell card to `deck.main_deck`.
    pub fn add_card(
        deck: &mut DeckProfile,
        name: &str,
        card_type: SpellCardType,
        pip_cost: u32,
        copies: u32,
    ) {
        deck.main_deck.push(DeckCardEntry {
            name: name.into(),
            card_type,
            school: deck.school,
            pip_cost,
            base_damage: if card_type == SpellCardType::DamageSingle
                || card_type == SpellCardType::DamageAoE
            {
                300.0
            } else {
                0.0
            },
            buff_percentage: 0.0,
            heal_amount: 0.0,
            is_treasure_card: false,
            copies,
        });
    }

    /// Removes all entries matching `name` from `deck.main_deck`.
    pub fn remove_card(deck: &mut DeckProfile, name: &str) {
        deck.main_deck
            .retain(|c| !c.name.eq_ignore_ascii_case(name));
    }
}

fn school_label(school: MagicSchool) -> &'static str {
    match school {
        MagicSchool::Fire => "Fire",
        MagicSchool::Ice => "Ice",
        MagicSchool::Storm => "Storm",
        MagicSchool::Myth => "Myth",
        MagicSchool::Life => "Life",
        MagicSchool::Death => "Death",
        MagicSchool::Balance => "Balance",
        MagicSchool::Sun => "Sun",
        MagicSchool::Star => "Star",
        MagicSchool::Moon => "Moon",
        MagicSchool::Shadow => "Shadow",
    }
}

fn five_school_aoe_kit(
    school: MagicSchool,
    level: u32,
) -> Option<(
    &'static str,
    &'static str,
    (&'static str, u32, f64),
    Option<(&'static str, u32, f64)>,
    Option<(&'static str, u32, f64)>,
)> {
    match school {
        MagicSchool::Storm if level >= 28 => Some((
            "Stormblade",
            "Storm Prism",
            ("Tempest", 4, 320.0),
            (level >= 48).then_some(("Storm Lord", 7, 690.0)),
            (level >= 100).then_some(("Glowbug Squall", 5, 940.0)),
        )),
        MagicSchool::Ice if level >= 26 => Some((
            "Iceblade",
            "Ice Prism",
            ("Blizzard", 4, 290.0),
            (level >= 48).then_some(("Frost Giant", 7, 475.0)),
            (level >= 108).then_some(("Snowball Barrage", 5, 650.0)),
        )),
        MagicSchool::Myth if level >= 22 => Some((
            "Mythblade",
            "Myth Prism",
            ("Humongofrog", 4, 325.0),
            (level >= 48).then_some(("Orthrus", 7, 700.0)),
            (level >= 108).then_some(("Mystic Colossus", 5, 880.0)),
        )),
        MagicSchool::Death if level >= 22 => Some((
            "Deathblade",
            "Death Prism",
            ("Ship of Fools", 4, 300.0),
            (level >= 48).then_some(("Scarecrow", 7, 590.0)),
            (level >= 100).then_some(("Call of Khrulhu", 5, 830.0)),
        )),
        MagicSchool::Balance if level >= 16 => Some((
            "Balanceblade",
            "Spirit Blade",
            ("Sandstorm", 4, 305.0),
            (level >= 48).then_some(("Power Nova", 7, 665.0)),
            (level >= 108).then_some(("Nested Fury", 5, 955.0)),
        )),
        _ => None,
    }
}

fn school_defaults(school: MagicSchool, level: u32) -> (&'static str, &'static str, f64, u32) {
    match school {
        MagicSchool::Storm => (
            "Stormblade",
            if level >= 28 {
                "Tempest"
            } else {
                "Lightning Bats"
            },
            245.0,
            2,
        ),
        MagicSchool::Ice => (
            "Iceblade",
            if level >= 38 {
                "Blizzard"
            } else {
                "Frost Beetle"
            },
            180.0,
            2,
        ),
        MagicSchool::Myth => (
            "Mythblade",
            if level >= 22 {
                "Humongofrog"
            } else {
                "Blood Bat"
            },
            200.0,
            2,
        ),
        MagicSchool::Life => (
            "Lifeblade",
            if level >= 48 {
                "Forest Lord"
            } else {
                "Leprechaun"
            },
            210.0,
            2,
        ),
        MagicSchool::Death => (
            "Deathblade",
            if level >= 48 { "Scarecrow" } else { "Ghoul" },
            205.0,
            2,
        ),
        MagicSchool::Balance => (
            "Balanceblade",
            if level >= 16 { "Sandstorm" } else { "Scarab" },
            185.0,
            2,
        ),
        _ => ("Fireblade", "Firecat", 100.0, 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_combat_deck_builder_and_tweaking() {
        let wiz = WizardProfile::default();
        let mut deck = CombatDeckBuilder::build_for(&wiz, DeckProfileTag::MobAoE);
        let initial_len = deck.main_deck.len();
        assert!(initial_len > 0);

        CombatDeckBuilder::add_card(&mut deck, "Fireblade", SpellCardType::BladeSelf, 0, 2);
        assert_eq!(deck.main_deck.len(), initial_len + 1);

        CombatDeckBuilder::remove_card(&mut deck, "Fireblade");
        assert_eq!(deck.main_deck.len(), initial_len);
    }

    #[test]
    fn test_synthesize_from_unlocked_builds_lean_aoe_deck_and_removal_first_diff() {
        let mut wiz = WizardProfile::default();
        wiz.school = MagicSchool::Storm;
        wiz.level = 68;
        let unlocked = vec![
            SpellInventoryEntry {
                name: "Tempest".into(),
                school: MagicSchool::Storm,
                card_type: SpellCardType::DamageAoE,
                pip_cost: 4,
                base_damage: 320.0,
                buff_percentage: 0.0,
                heal_amount: 0.0,
                max_copies: 4,
            },
            SpellInventoryEntry {
                name: "Stormblade".into(),
                school: MagicSchool::Storm,
                card_type: SpellCardType::BladeSelf,
                pip_cost: 0,
                base_damage: 0.0,
                buff_percentage: 0.35,
                heal_amount: 0.0,
                max_copies: 4,
            },
            SpellInventoryEntry {
                name: "Colossal".into(),
                school: MagicSchool::Sun,
                card_type: SpellCardType::EnchantDamage,
                pip_cost: 0,
                base_damage: 275.0,
                buff_percentage: 0.0,
                heal_amount: 0.0,
                max_copies: 4,
            },
        ];
        let current = vec![DeckCardEntry::new(
            "Thunder Snake",
            MagicSchool::Storm,
            SpellCardType::DamageSingle,
            4,
            1,
        )
        .with_damage(105.0)];

        let plan = CombatDeckBuilder::synthesize_from_unlocked(
            &wiz,
            DeckProfileTag::MobAoE,
            &unlocked,
            &current,
        );
        assert!(plan.warnings.is_empty());
        assert_eq!(plan.target_deck.total_main_copies(), 6);
        assert!(
            matches!(plan.diff_ops.first(), Some(DeckDiffOp::RemoveCard { name, copies: 4 }) if name == "Thunder Snake")
        );
    }

    #[test]
    fn test_fire_and_life_quest_vs_farm_profiles_emit_path_a_aoes_and_amber_spells() {
        let mut fire_wiz = WizardProfile::default();
        fire_wiz.school = MagicSchool::Fire;
        fire_wiz.level = 110;

        let fire_farm = CombatDeckBuilder::build_for_mode(
            &fire_wiz,
            DeckProfileTag::MobAoE,
            SpellActivityMode::Farming,
        );
        assert!(fire_farm
            .main_deck
            .iter()
            .any(|c| c.name == "Meteor Strike" && c.card_type == SpellCardType::DamageAoE));
        assert!(!fire_farm.main_deck.iter().any(|c| c.name == "Fire Dragon"));

        let fire_quest = CombatDeckBuilder::build_for_mode(
            &fire_wiz,
            DeckProfileTag::BossFeint,
            SpellActivityMode::Questing,
        );
        assert!(fire_quest
            .main_deck
            .iter()
            .any(|c| c.name == "Fire Dragon" && c.card_type == SpellCardType::DamageAoE));
        assert!(fire_quest
            .main_deck
            .iter()
            .any(|c| c.name == "Raging Bull" && c.card_type == SpellCardType::DamageAoE));
        assert!(fire_quest.main_deck.iter().any(|c| c.name == "Epic"));

        let mut life_wiz = fire_wiz;
        life_wiz.school = MagicSchool::Life;
        let life_farm = CombatDeckBuilder::build_for_mode(
            &life_wiz,
            DeckProfileTag::MobAoE,
            SpellActivityMode::Farming,
        );
        assert!(life_farm
            .main_deck
            .iter()
            .any(|c| c.name == "Ratatoskr's Spin" && c.card_type == SpellCardType::DamageAoE));

        let life_quest = CombatDeckBuilder::build_for_mode(
            &life_wiz,
            DeckProfileTag::HealSupport,
            SpellActivityMode::Questing,
        );
        assert!(life_quest
            .main_deck
            .iter()
            .any(|c| c.name == "Forest Lord" && c.card_type == SpellCardType::DamageAoE));
        assert!(life_quest
            .main_deck
            .iter()
            .any(|c| c.name == "Pigsie" && c.card_type == SpellCardType::HealSelf));
    }

    #[test]
    fn test_all_seven_schools_tutorial_to_endgame_decks_emit_real_aoes() {
        for (school, level, expected_aoe) in [
            (MagicSchool::Fire, 110, "Meteor Strike"),
            (MagicSchool::Life, 110, "Forest Lord"),
            (MagicSchool::Storm, 110, "Storm Lord"),
            (MagicSchool::Ice, 110, "Frost Giant"),
            (MagicSchool::Myth, 110, "Orthrus"),
            (MagicSchool::Death, 110, "Scarecrow"),
            (MagicSchool::Balance, 110, "Power Nova"),
        ] {
            let prof = WizardProfile {
                level,
                school,
                ..WizardProfile::default()
            };
            let deck = CombatDeckBuilder::build_for_mode(
                &prof,
                DeckProfileTag::MobAoE,
                SpellActivityMode::Questing,
            );
            assert!(
                deck.main_deck
                    .iter()
                    .any(|c| c.name == expected_aoe && c.card_type == SpellCardType::DamageAoE),
                "expected {school:?} Lv {level} Questing deck to contain {expected_aoe}: {:?}",
                deck.main_deck.iter().map(|c| &c.name).collect::<Vec<_>>()
            );
        }

        // Starter Lv 5 wizards keep single-target / early spells via school_defaults fallback.
        let starter_storm = WizardProfile {
            level: 5,
            school: MagicSchool::Storm,
            ..WizardProfile::default()
        };
        let starter_deck = CombatDeckBuilder::build_for(&starter_storm, DeckProfileTag::MobAoE);
        assert!(starter_deck
            .main_deck
            .iter()
            .any(|c| c.name == "Lightning Bats"));
    }
}
