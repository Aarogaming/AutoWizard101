//! `combat_knowledge_pack`: Softcoded, game-pack-loadable combat knowledge rules.
//!
//! Supplies data-driven school resist/boost affinity matrices, spell semantic overrides
//! (School Prisms, Death Lifesteal Drains, Buff Enchants like *Sharpened Blade* / *Potent Trap*,
//! Personal Auras, Global Field bubbles, source stacking groups), and named Boss Cheat profiles.
//!
//! Designed to be loaded from `combat_knowledge.json` inside any onboarded game pack directory
//! and merged over `CombatKnowledgePack::w101_default()`, keeping tactical mechanics softcoded
//! rather than hardcoded in C# or evaluator branches.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.combat.knowledge-rules",
        inputs: &["knowledge-pack", "encounter-observation"],
        outputs: &["enriched-turn", "distilled-observation"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::combat_turn_evaluator::{
    BossCheatRule, CheatEffect, CheatInterruptPhase, CheatTriggerCondition, CombatCardCandidate,
    CombatTurnEvaluator, CombatantState, CounterConstraint, MagicSchool, SpellCardType,
};

fn default_true() -> bool {
    true
}

fn default_version() -> u32 {
    1
}

/// Softcoded school-vs-school resistance / boost rule.
///
/// Follows `CombatantState::school_resistance` sign convention:
/// - Positive `resist` (e.g. `0.80`) = 80% resistance (`multiplier *= 0.20` before pierce).
/// - Negative `resist` (e.g. `-0.35`) = +35% opposite-school boost (`multiplier *= 1.35`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SchoolAffinityRule {
    pub target_school: MagicSchool,
    pub attack_school: MagicSchool,
    pub resist: f64,
}

impl Default for SchoolAffinityRule {
    fn default() -> Self {
        Self {
            target_school: MagicSchool::Fire,
            attack_school: MagicSchool::Fire,
            resist: 0.0,
        }
    }
}

impl SchoolAffinityRule {
    pub const fn new(target_school: MagicSchool, attack_school: MagicSchool, resist: f64) -> Self {
        Self {
            target_school,
            attack_school,
            resist,
        }
    }
}

/// Softcoded metadata rule enriching spell cards and active combat modifiers by name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SoftcodedSpellRule {
    pub spell_name: String,
    /// If `Some(to_school)`, casting this trap places a prism converting `from_school` (defaults
    /// to `card.school` or `prism_from_school`) into `to_school`.
    pub prism_from_school: Option<MagicSchool>,
    pub converts_to_school: Option<MagicSchool>,
    /// Fraction of dealt damage returned to caster as health (e.g. `0.50` for Death drains).
    pub drain_ratio: f64,
    /// Personal aura (4-round self-empowerment such as *Frenzy*, *Berserk*, *Fortify*).
    pub is_aura: bool,
    /// Global bubble field (*Wyldfire*, *Balefire*, *Darkwind*, *Sanctuary*).
    pub is_global: bool,
    /// Sun buff-enchantment (*Sharpened Blade*, *Potent Trap*) that pairs with `BladeSelf`/`TrapEnemy`.
    pub is_buff_enchant: bool,
    /// Optional buff fraction override (e.g. `0.10` for *Sharpened Blade* / *Potent Trap*).
    pub buff_override: Option<f64>,
    /// Optional pierce fraction override (`0.0..=1.0`).
    pub pierce_override: Option<f64>,
    /// Optional accuracy fraction override (`0.0..=1.0`).
    pub accuracy_override: Option<f64>,
    /// Canonical stacking group key (cards sharing the same key & origin do not stack).
    pub source_group: Option<String>,
}

/// Softcoded encounter profile attaching cheats and custom affinities to a named boss/enemy.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BossCombatProfile {
    pub boss_name: String,
    pub cheats: Vec<BossCheatRule>,
    pub custom_affinities: Vec<(MagicSchool, f64)>,
}

/// Live-observed boss interrupt cheat or school resistance anomaly suitable for automatic
/// distillation into `combat_knowledge.json` (`combat.distill-encounter`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ObservedCheatKind {
    RemovedPlayerBlades,
    RemovedEnemyTraps,
    PunishedHealing,
    CappedHitDamage {
        observed_cap: f64,
    },
    RequireDoTShields,
    ObservedSchoolResist {
        attack_school: MagicSchool,
        resist_fraction: f64,
    },
}

/// Observation payload emitted after live combat witnesses an unmapped boss mechanic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistilledEncounterObservation {
    pub boss_name: String,
    pub active_round: Option<u32>,
    pub trigger_spell_type: Option<SpellCardType>,
    pub anomaly: ObservedCheatKind,
}

/// Complete softcoded combat knowledge pack loadable from JSON per game workspace/pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CombatKnowledgePack {
    pub pack_id: String,
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_true")]
    pub apply_default_school_affinities: bool,
    pub apply_pve_damage_soft_cap: bool,
    pub school_affinities: Vec<SchoolAffinityRule>,
    pub spell_rules: Vec<SoftcodedSpellRule>,
    pub boss_profiles: Vec<BossCombatProfile>,
}

impl Default for CombatKnowledgePack {
    fn default() -> Self {
        Self::w101_default()
    }
}

impl CombatKnowledgePack {
    /// Canonical baseline Wizard101 softcoded combat pack (Elemental/Spirit opposite affinities,
    /// School Prisms, Death Drains, Sun Buff Enchants, Auras, Global Bubbles, and classic Bosses).
    pub fn w101_default() -> Self {
        let school_affinities = vec![
            // Elemental pairs: Fire <-> Ice, Storm <-> Myth
            SchoolAffinityRule::new(MagicSchool::Fire, MagicSchool::Fire, 0.80),
            SchoolAffinityRule::new(MagicSchool::Fire, MagicSchool::Ice, -0.35),
            SchoolAffinityRule::new(MagicSchool::Ice, MagicSchool::Ice, 0.80),
            SchoolAffinityRule::new(MagicSchool::Ice, MagicSchool::Fire, -0.35),
            SchoolAffinityRule::new(MagicSchool::Storm, MagicSchool::Storm, 0.80),
            SchoolAffinityRule::new(MagicSchool::Storm, MagicSchool::Myth, -0.35),
            SchoolAffinityRule::new(MagicSchool::Myth, MagicSchool::Myth, 0.80),
            SchoolAffinityRule::new(MagicSchool::Myth, MagicSchool::Storm, -0.35),
            // Spirit pairs: Life <-> Death
            SchoolAffinityRule::new(MagicSchool::Life, MagicSchool::Life, 0.80),
            SchoolAffinityRule::new(MagicSchool::Life, MagicSchool::Death, -0.35),
            SchoolAffinityRule::new(MagicSchool::Death, MagicSchool::Death, 0.80),
            SchoolAffinityRule::new(MagicSchool::Death, MagicSchool::Life, -0.35),
            // Balance resists Balance moderately
            SchoolAffinityRule::new(MagicSchool::Balance, MagicSchool::Balance, 0.50),
        ];

        let mut spell_rules = Vec::new();

        // School Prisms
        for (name, from, to) in [
            ("Fire Prism", MagicSchool::Fire, MagicSchool::Ice),
            ("Ice Prism", MagicSchool::Ice, MagicSchool::Fire),
            ("Storm Prism", MagicSchool::Storm, MagicSchool::Myth),
            ("Myth Prism", MagicSchool::Myth, MagicSchool::Storm),
            ("Life Prism", MagicSchool::Life, MagicSchool::Death),
            ("Death Prism", MagicSchool::Death, MagicSchool::Life),
        ] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: name.to_string(),
                prism_from_school: Some(from),
                converts_to_school: Some(to),
                accuracy_override: Some(1.0),
                source_group: Some(normalize_spell_stem(name)),
                ..Default::default()
            });
        }

        // Death Lifesteal / Drain spells (50% heal return)
        for drain_spell in [
            "Ghoul",
            "Vampire",
            "Wraith",
            "Scarecrow",
            "Dr. Von's Monster",
            "Khrulhu",
            "Winged Sorrow",
            "Ship of Fools",
            "Lulu",
        ] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: drain_spell.to_string(),
                drain_ratio: 0.50,
                ..Default::default()
            });
        }

        // Sun Buff Enchants (Sharpened Blade / Potent Trap)
        spell_rules.push(SoftcodedSpellRule {
            spell_name: "Sharpened Blade".to_string(),
            is_buff_enchant: true,
            buff_override: Some(0.10),
            accuracy_override: Some(1.0),
            source_group: Some("sharpened_blade".to_string()),
            ..Default::default()
        });
        spell_rules.push(SoftcodedSpellRule {
            spell_name: "Potent Trap".to_string(),
            is_buff_enchant: true,
            buff_override: Some(0.10),
            accuracy_override: Some(1.0),
            source_group: Some("potent_trap".to_string()),
            ..Default::default()
        });

        // Personal Star & Shadow Auras
        for (aura_name, bonus, pierce) in [
            ("Frenzy", 0.40, None),
            ("Berserk", 0.30, None),
            ("Amplify", 0.15, None),
            ("Furnace", 0.25, None),
            ("Galvanic Field", 0.25, None),
            ("Reliquary", 0.25, None),
            ("Morganthe's Requiem", 0.25, None),
            ("Infallible", 0.0, Some(0.15)),
            ("Shadow Shrike", 0.10, Some(0.50)),
            ("Shadow Sentinel", 0.25, None),
            ("Punish", 0.20, Some(0.10)),
            ("Fortify", 0.15, None),
            ("Brace", 0.20, None),
        ] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: aura_name.to_string(),
                is_aura: true,
                buff_override: if bonus > 0.0 { Some(bonus) } else { None },
                pierce_override: pierce,
                accuracy_override: Some(1.0),
                source_group: Some(normalize_spell_stem(aura_name)),
                ..Default::default()
            });
        }

        // Global Field Bubbles
        for (global_name, bonus) in [
            ("Wyldfire", 0.25),
            ("Balefire", 0.35),
            ("Darkwind", 0.25),
            ("Time of Legend", 0.25),
            ("Doom and Gloom", 0.0),
            ("Sanctuary", 0.0),
            ("Power Play", 0.0),
        ] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: global_name.to_string(),
                is_global: true,
                buff_override: if bonus > 0.0 { Some(bonus) } else { None },
                accuracy_override: Some(1.0),
                source_group: Some(normalize_spell_stem(global_name)),
                ..Default::default()
            });
        }

        // Mass School Prisms (Arc 2/3 multi-enemy conversions)
        for (name, from, to) in [
            ("Mass Fire Prism", MagicSchool::Fire, MagicSchool::Ice),
            ("Mass Ice Prism", MagicSchool::Ice, MagicSchool::Fire),
            ("Mass Storm Prism", MagicSchool::Storm, MagicSchool::Myth),
            ("Mass Myth Prism", MagicSchool::Myth, MagicSchool::Storm),
            ("Mass Life Prism", MagicSchool::Life, MagicSchool::Death),
            ("Mass Death Prism", MagicSchool::Death, MagicSchool::Life),
        ] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: name.to_string(),
                prism_from_school: Some(from),
                converts_to_school: Some(to),
                accuracy_override: Some(1.0),
                source_group: Some(normalize_spell_stem(name)),
                ..Default::default()
            });
        }

        // Additional Death Lifesteal Drains & Lore Spells
        for drain_spell in [
            "Deer Knight",
            "Lord Nightshade",
            "Nosferabbit",
            "Call of Khrulhu",
        ] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: drain_spell.to_string(),
                drain_ratio: 0.50,
                ..Default::default()
            });
        }

        // Canonical Blades, Tri-Blades, Traps, Feint, & Indemnity/Aegis Enchants
        for (charm_or_ward, buff, group) in [
            ("Elemental Blade", 0.35, "elemental_blade"),
            ("Spirit Blade", 0.35, "spirit_blade"),
            ("Balanceblade", 0.25, "balanceblade"),
            ("Bladestorm", 0.20, "bladestorm"),
            ("Dragonblade", 0.30, "dragonblade"),
            ("Elemental Trap", 0.25, "elemental_trap"),
            ("Spirit Trap", 0.25, "spirit_trap"),
            ("Hex", 0.30, "hex"),
            ("Curse", 0.20, "curse"),
            ("Feint", 0.70, "feint"),
        ] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: charm_or_ward.to_string(),
                buff_override: Some(buff),
                accuracy_override: Some(1.0),
                source_group: Some(group.to_string()),
                ..Default::default()
            });
        }
        for prot_enchant in ["Indemnity", "Aegis"] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: prot_enchant.to_string(),
                is_buff_enchant: true,
                accuracy_override: Some(1.0),
                source_group: Some(normalize_spell_stem(prot_enchant)),
                ..Default::default()
            });
        }

        // Arc 4 / Endgame Archmastery & Wallaru Death Lifesteal Drains
        for endgame_drain in ["Snack Attack", "Grim Reader", "Count Croakula"] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: endgame_drain.to_string(),
                drain_ratio: 0.50,
                ..Default::default()
            });
        }

        // Arc 1 - Arc 4 Iconic Cheating Boss Profiles (overridable/extensible via combat_knowledge.json)
        let boss_profiles = vec![
            BossCombatProfile {
                boss_name: "The Rat".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Polaris Rasputin Trap Cleanse",
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps)],
                custom_affinities: vec![(MagicSchool::Shadow, 0.50)],
            },
            BossCombatProfile {
                boss_name: "Medulla".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Pork-Mind Blade Confusion",
                    CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveCharms,
                )
                .with_counter_constraint(CounterConstraint::ForbidBlades)],
                custom_affinities: vec![(MagicSchool::Myth, 0.70)],
            },
            BossCombatProfile {
                boss_name: "Storm Titan".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Husk Trident DoT Requirement",
                    CheatTriggerCondition::RoundNumber {
                        modulo: 1,
                        offset: 0,
                    },
                    CheatInterruptPhase::EndOfRound,
                    CheatEffect::CastSpell {
                        spell_name: "Titan Beam".to_string(),
                        target_pedestal: 4,
                    },
                )
                .with_counter_constraint(CounterConstraint::RequireDamageOverTime)],
                custom_affinities: vec![(MagicSchool::Storm, 0.80)],
            },
            BossCombatProfile {
                boss_name: "King Detritus".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Garbage Royal Trap Cleanse",
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps)],
                custom_affinities: vec![(MagicSchool::Fire, 0.70)],
            },
            BossCombatProfile {
                boss_name: "Judge Veg".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Karamelle Sugar Shield Cap",
                    CheatTriggerCondition::RoundNumber {
                        modulo: 1,
                        offset: 0,
                    },
                    CheatInterruptPhase::PassiveAura,
                    CheatEffect::ApplyAura {
                        aura_name: "SugarCap".to_string(),
                    },
                )
                .with_counter_constraint(CounterConstraint::CapDamagePerHit(40_000.0))],
                custom_affinities: vec![(MagicSchool::Life, 0.70), (MagicSchool::Shadow, 0.45)],
            },
            BossCombatProfile {
                boss_name: "Aeon of Atavus".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Novus Polymorph Anti-Blade",
                    CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveCharms,
                )
                .with_counter_constraint(CounterConstraint::ForbidBlades)],
                custom_affinities: vec![(MagicSchool::Balance, 0.60)],
            },
            BossCombatProfile {
                boss_name: "Freddie Kroaker".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Wallaru Nightmare Anti-Heal",
                    CheatTriggerCondition::SpellCastType(SpellCardType::HealSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::InterruptStun,
                )
                .with_counter_constraint(CounterConstraint::ForbidHealing)],
                custom_affinities: vec![(MagicSchool::Death, 0.75)],
            },
            BossCombatProfile {
                boss_name: "Malus".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Dreaming Trap Purge",
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps)],
                custom_affinities: vec![(MagicSchool::Shadow, 0.60)],
            },
            BossCombatProfile {
                boss_name: "Grubb".to_string(),
                cheats: Vec::new(),
                custom_affinities: vec![(MagicSchool::Death, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Luska Charmbeak".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Trap Detonation Retaliation",
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps)],
                custom_affinities: vec![(MagicSchool::Myth, 0.80), (MagicSchool::Storm, 0.40)],
            },
            BossCombatProfile {
                boss_name: "Sylster Glowstorm".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Disarming Bolt Blade Strip",
                    CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveCharms,
                )
                .with_counter_constraint(CounterConstraint::ForbidBlades)],
                custom_affinities: vec![(MagicSchool::Storm, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Ervin Barksdale".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Tower Of The Helephant Anti-Trap",
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps)],
                custom_affinities: Vec::new(),
            },
            BossCombatProfile {
                boss_name: "Gladiator Dimachaerus".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Sandstorm Heal Punish",
                    CheatTriggerCondition::SpellCastType(SpellCardType::HealSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::InterruptStun,
                )
                .with_counter_constraint(CounterConstraint::ForbidHealing)],
                custom_affinities: vec![(MagicSchool::Balance, 0.60)],
            },
            BossCombatProfile {
                boss_name: "Cronus".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Tartarus Blade Strip",
                    CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveCharms,
                )
                .with_counter_constraint(CounterConstraint::ForbidBlades)],
                custom_affinities: vec![(MagicSchool::Balance, 0.65)],
            },
            BossCombatProfile {
                boss_name: "Yevgeny NightCreeper".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Darkmoor Graveyard Blade Strip",
                    CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveCharms,
                )
                .with_counter_constraint(CounterConstraint::ForbidBlades)],
                custom_affinities: vec![(MagicSchool::Death, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Shane von Shane".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Upper Halls Trap Cleanse",
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps)],
                custom_affinities: vec![(MagicSchool::Death, 0.75)],
            },
            BossCombatProfile {
                boss_name: "Malistaire the Undying".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Doom And Gloom Heal Retaliation",
                    CheatTriggerCondition::SpellCastType(SpellCardType::HealSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::CastSpell {
                        spell_name: "Shadow Gaze".to_string(),
                        target_pedestal: 4,
                    },
                )
                .with_counter_constraint(CounterConstraint::ForbidHealing)],
                custom_affinities: Vec::new(),
            },
            BossCombatProfile {
                boss_name: "Belloq".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Ra Retaliation Unless Hit Every Round",
                    CheatTriggerCondition::RoundNumber {
                        modulo: 1,
                        offset: 0,
                    },
                    CheatInterruptPhase::EndOfRound,
                    CheatEffect::CastSpell {
                        spell_name: "Ra".to_string(),
                        target_pedestal: 4,
                    },
                )
                .with_counter_constraint(CounterConstraint::RequireDamageOverTime)],
                custom_affinities: Vec::new(),
            },
            BossCombatProfile {
                boss_name: "The Devourer".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Catacombs Damage Absorption Cap",
                    CheatTriggerCondition::RoundNumber {
                        modulo: 1,
                        offset: 0,
                    },
                    CheatInterruptPhase::PassiveAura,
                    CheatEffect::ApplyAura {
                        aura_name: "DevourShield".to_string(),
                    },
                )
                .with_counter_constraint(CounterConstraint::CapDamagePerHit(25_000.0))],
                custom_affinities: vec![(MagicSchool::Shadow, 0.50)],
            },
            // Arc 3 Polaris Bosses (derived from WizWiki Companion cheat & school records)
            BossCombatProfile {
                boss_name: "Warden Vissarovich".to_string(),
                cheats: Vec::new(),
                custom_affinities: vec![(MagicSchool::Ice, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Assistant Warden Porfiry".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Basstille Anti-Aura Supernova",
                    CheatTriggerCondition::RoundNumber {
                        modulo: 1,
                        offset: 0,
                    },
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::CastSpell {
                        spell_name: "Supernova".to_string(),
                        target_pedestal: 4,
                    },
                )
                .with_counter_constraint(CounterConstraint::ForbidAuras)],
                custom_affinities: vec![(MagicSchool::Balance, 0.70)],
            },
            BossCombatProfile {
                boss_name: "Ivan".to_string(),
                cheats: Vec::new(),
                custom_affinities: vec![(MagicSchool::Fire, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Numbskull Chieftain".to_string(),
                cheats: vec![
                    BossCheatRule::new(
                        "Frozen Tears Triple-Charm Centaur Counter",
                        CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::RemoveCharms,
                    )
                    .with_counter_constraint(CounterConstraint::ForbidBlades),
                    BossCheatRule::new(
                        "Frozen Tears Anti-Trap Spirit/Elemental Shields",
                        CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::ApplyAura {
                            aura_name: "DualSchoolShield".to_string(),
                        },
                    )
                    .with_counter_constraint(CounterConstraint::ForbidTraps),
                    BossCheatRule::new(
                        "Frozen Tears Pet Guiding Light Heal Match",
                        CheatTriggerCondition::SpellCastType(SpellCardType::HealSelf),
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::CastSpell {
                            spell_name: "Guiding Light".to_string(),
                            target_pedestal: 0,
                        },
                    )
                    .with_counter_constraint(CounterConstraint::ForbidHealing),
                ],
                custom_affinities: vec![(MagicSchool::Life, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Tajniak".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Sunless Shrine Anti-Feint Swap Ward",
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps)],
                custom_affinities: vec![(MagicSchool::Life, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Omen Stribog".to_string(),
                cheats: vec![
                    BossCheatRule::new(
                        "Omen Hideout Anti-Feint Trap Removal",
                        CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::RemoveWards,
                    )
                    .with_counter_constraint(CounterConstraint::ForbidTraps),
                    BossCheatRule::new(
                        "Dark Sentinel Anti-Charm Enfeeble",
                        CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::RemoveCharms,
                    )
                    .with_counter_constraint(CounterConstraint::ForbidBlades),
                ],
                custom_affinities: vec![(MagicSchool::Shadow, 0.60)],
            },
            BossCombatProfile {
                boss_name: "Baba Yaga".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Statue Garden Positive-Ward Shatter",
                    CheatTriggerCondition::SpellCastType(SpellCardType::ShieldSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )],
                custom_affinities: vec![(MagicSchool::Myth, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Snowbeard".to_string(),
                cheats: Vec::new(),
                custom_affinities: vec![(MagicSchool::Life, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Detolli the Destroyer".to_string(),
                cheats: vec![
                    BossCheatRule::new(
                        "Sunken Tower Anti-Blade Trigger",
                        CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::RemoveCharms,
                    )
                    .with_counter_constraint(CounterConstraint::ForbidBlades),
                    BossCheatRule::new(
                        "Sunken Tower Anti-Aura Trigger",
                        CheatTriggerCondition::RoundNumber {
                            modulo: 1,
                            offset: 0,
                        },
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::ApplyAura {
                            aura_name: "DetolliSurge".to_string(),
                        },
                    )
                    .with_counter_constraint(CounterConstraint::ForbidAuras),
                ],
                custom_affinities: vec![(MagicSchool::Fire, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Ygor".to_string(),
                cheats: Vec::new(),
                custom_affinities: vec![(MagicSchool::Death, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Colonel Ivanenko".to_string(),
                cheats: vec![
                    BossCheatRule::new(
                        "Urville Station Anti-Feint Tower Shield",
                        CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::ApplyAura {
                            aura_name: "TowerShield".to_string(),
                        },
                    )
                    .with_counter_constraint(CounterConstraint::ForbidTraps),
                    BossCheatRule::new(
                        "Urville Station Anti-Heal Current",
                        CheatTriggerCondition::SpellCastType(SpellCardType::HealSelf),
                        CheatInterruptPhase::ImmediateReaction,
                        CheatEffect::CastSpell {
                            spell_name: "Healing Current".to_string(),
                            target_pedestal: 0,
                        },
                    )
                    .with_counter_constraint(CounterConstraint::ForbidHealing),
                ],
                custom_affinities: vec![(MagicSchool::Storm, 0.80)],
            },
            BossCombatProfile {
                boss_name: "Ludus the Beastmaster".to_string(),
                cheats: vec![BossCheatRule::new(
                    "Urville Kennels Anti-Feint/Trap Swap Ward",
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps)],
                custom_affinities: vec![(MagicSchool::Balance, 0.70)],
            },
        ];

        Self {
            pack_id: "w101.combat.default".to_string(),
            version: 1,
            apply_default_school_affinities: true,
            apply_pve_damage_soft_cap: false,
            school_affinities,
            spell_rules,
            boss_profiles,
        }
    }

    /// Overlays user/workspace-specific pack rules on top of `self`.
    /// Matching spell rules, school affinities, and boss profiles replace baseline entries;
    /// new rules are appended.
    pub fn merge(&mut self, overlay: CombatKnowledgePack) {
        if !overlay.pack_id.is_empty() {
            self.pack_id = overlay.pack_id;
        }
        self.version = overlay.version.max(self.version);
        self.apply_default_school_affinities = overlay.apply_default_school_affinities;
        self.apply_pve_damage_soft_cap =
            self.apply_pve_damage_soft_cap || overlay.apply_pve_damage_soft_cap;

        for rule in overlay.school_affinities {
            if let Some(existing) = self.school_affinities.iter_mut().find(|r| {
                r.target_school == rule.target_school && r.attack_school == rule.attack_school
            }) {
                *existing = rule;
            } else {
                self.school_affinities.push(rule);
            }
        }

        for rule in overlay.spell_rules {
            let needle = normalize_spell_stem(&rule.spell_name);
            if let Some(existing) = self
                .spell_rules
                .iter_mut()
                .find(|r| normalize_spell_stem(&r.spell_name) == needle)
            {
                *existing = rule;
            } else {
                self.spell_rules.push(rule);
            }
        }

        for boss in overlay.boss_profiles {
            let needle = normalize_spell_stem(&boss.boss_name);
            if let Some(existing) = self
                .boss_profiles
                .iter_mut()
                .find(|b| normalize_spell_stem(&b.boss_name) == needle)
            {
                for cheat in boss.cheats {
                    if let Some(ex_cheat) =
                        existing.cheats.iter_mut().find(|c| c.name == cheat.name)
                    {
                        *ex_cheat = cheat;
                    } else {
                        existing.cheats.push(cheat);
                    }
                }
                for (school, resist) in boss.custom_affinities {
                    if let Some(ex_aff) = existing
                        .custom_affinities
                        .iter_mut()
                        .find(|(s, _)| *s == school)
                    {
                        ex_aff.1 = resist;
                    } else {
                        existing.custom_affinities.push((school, resist));
                    }
                }
            } else {
                self.boss_profiles.push(boss);
            }
        }
    }

    /// Distills an observed live boss cheat or school immunity anomaly into this knowledge pack
    /// so subsequent turns and future encounters automatically counter it (`combat.distill-encounter`).
    pub fn distill_encounter_observation(&mut self, obs: &DistilledEncounterObservation) {
        let needle = normalize_spell_stem(&obs.boss_name);
        if needle.is_empty() {
            return;
        }
        let idx = self
            .boss_profiles
            .iter()
            .position(|b| normalize_spell_stem(&b.boss_name) == needle)
            .unwrap_or_else(|| {
                self.boss_profiles.push(BossCombatProfile {
                    boss_name: obs.boss_name.clone(),
                    cheats: Vec::new(),
                    custom_affinities: Vec::new(),
                });
                self.boss_profiles.len() - 1
            });
        let profile = &mut self.boss_profiles[idx];

        let fallback_trigger = if let Some(sp_type) = obs.trigger_spell_type {
            CheatTriggerCondition::SpellCastType(sp_type)
        } else if let Some(rnd) = obs.active_round.filter(|r| *r > 0) {
            CheatTriggerCondition::RoundNumber {
                modulo: rnd,
                offset: 0,
            }
        } else {
            CheatTriggerCondition::RoundNumber {
                modulo: 1,
                offset: 0,
            }
        };

        match &obs.anomaly {
            ObservedCheatKind::ObservedSchoolResist {
                attack_school,
                resist_fraction,
            } => {
                if let Some(ex) = profile
                    .custom_affinities
                    .iter_mut()
                    .find(|(s, _)| s == attack_school)
                {
                    ex.1 = *resist_fraction;
                } else {
                    profile
                        .custom_affinities
                        .push((*attack_school, *resist_fraction));
                }
            }
            ObservedCheatKind::RemovedPlayerBlades => {
                let rule = BossCheatRule::new(
                    format!("Distilled: {} Anti-Blade", obs.boss_name),
                    CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveCharms,
                )
                .with_counter_constraint(CounterConstraint::ForbidBlades);
                upsert_cheat(&mut profile.cheats, rule);
            }
            ObservedCheatKind::RemovedEnemyTraps => {
                let rule = BossCheatRule::new(
                    format!("Distilled: {} Anti-Trap", obs.boss_name),
                    CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::RemoveWards,
                )
                .with_counter_constraint(CounterConstraint::ForbidTraps);
                upsert_cheat(&mut profile.cheats, rule);
            }
            ObservedCheatKind::PunishedHealing => {
                let rule = BossCheatRule::new(
                    format!("Distilled: {} Anti-Heal", obs.boss_name),
                    CheatTriggerCondition::SpellCastType(SpellCardType::HealSelf),
                    CheatInterruptPhase::ImmediateReaction,
                    CheatEffect::InterruptStun,
                )
                .with_counter_constraint(CounterConstraint::ForbidHealing);
                upsert_cheat(&mut profile.cheats, rule);
            }
            ObservedCheatKind::CappedHitDamage { observed_cap } => {
                let rule = BossCheatRule::new(
                    format!("Distilled: {} Damage Cap", obs.boss_name),
                    fallback_trigger,
                    CheatInterruptPhase::PassiveAura,
                    CheatEffect::ApplyAura {
                        aura_name: "DamageCap".to_string(),
                    },
                )
                .with_counter_constraint(CounterConstraint::CapDamagePerHit(*observed_cap));
                upsert_cheat(&mut profile.cheats, rule);
            }
            ObservedCheatKind::RequireDoTShields => {
                let rule = BossCheatRule::new(
                    format!("Distilled: {} DoT Required", obs.boss_name),
                    fallback_trigger,
                    CheatInterruptPhase::PassiveAura,
                    CheatEffect::ApplyAura {
                        aura_name: "DoTRequired".to_string(),
                    },
                )
                .with_counter_constraint(CounterConstraint::RequireDamageOverTime);
                upsert_cheat(&mut profile.cheats, rule);
            }
        }
    }

    /// Looks up a softcoded spell rule by card or modifier name (handling `"TC:"` / `"Item:"` prefixes).
    pub fn find_spell_rule(&self, raw_name: &str) -> Option<&SoftcodedSpellRule> {
        let stem = strip_origin_prefix(raw_name);
        let needle = normalize_spell_stem(stem);
        self.spell_rules
            .iter()
            .find(|r| normalize_spell_stem(&r.spell_name) == needle)
    }

    /// Enriches a full combat turn (`evaluator`, `player`, `enemies`, `hand`) with softcoded
    /// school resist/boost matrices, boss cheat profiles, active enemy prisms from trap names,
    /// and spell card semantics (prisms, drains, buff-enchants, auras, globals, stacking keys).
    pub fn enrich_turn(
        &self,
        evaluator: &mut CombatTurnEvaluator,
        player: &mut CombatantState,
        enemies: &mut [CombatantState],
        hand: &mut [CombatCardCandidate],
    ) {
        if self.apply_pve_damage_soft_cap {
            evaluator.apply_pve_damage_soft_cap = true;
        }

        // Normalize player active blade keys
        player.active_blade_keys = player
            .active_blade_keys
            .iter()
            .map(|k| canonical_source_key(k, self.find_spell_rule(k)))
            .collect();

        // Enrich enemies: boss profiles, school affinities, active trap keys, and active prisms
        for enemy in enemies.iter_mut() {
            let boss_needle = normalize_spell_stem(&enemy.name);
            if let Some(profile) = self
                .boss_profiles
                .iter()
                .find(|b| normalize_spell_stem(&b.boss_name) == boss_needle)
            {
                for cheat in &profile.cheats {
                    if !enemy.cheats.iter().any(|c| c.name == cheat.name) {
                        enemy.cheats.push(cheat.clone());
                    }
                }
                for &(atk_school, resist) in &profile.custom_affinities {
                    if !enemy
                        .school_affinities
                        .iter()
                        .any(|(s, _)| *s == atk_school)
                    {
                        enemy.school_affinities.push((atk_school, resist));
                    }
                }
            }

            if self.apply_default_school_affinities {
                for rule in &self.school_affinities {
                    if rule.target_school == enemy.school
                        && !enemy
                            .school_affinities
                            .iter()
                            .any(|(s, _)| *s == rule.attack_school)
                    {
                        enemy
                            .school_affinities
                            .push((rule.attack_school, rule.resist));
                    }
                }
            }

            // Detect active prisms from observed trap names & canonicalize trap keys
            let mut canonical_traps = Vec::with_capacity(enemy.active_trap_keys.len());
            for raw_trap in &enemy.active_trap_keys {
                let matched_rule = self.find_spell_rule(raw_trap);
                if let Some(rule) = matched_rule {
                    if let Some(to_school) = rule.converts_to_school {
                        let from_school = rule.prism_from_school.unwrap_or(enemy.school);
                        if !enemy.active_prisms.contains(&(from_school, to_school)) {
                            enemy.active_prisms.push((from_school, to_school));
                        }
                    }
                }
                canonical_traps.push(canonical_source_key(raw_trap, matched_rule));
            }
            enemy.active_trap_keys = canonical_traps;
        }

        // Enrich hand cards
        for card in hand.iter_mut() {
            let matched_rule = self.find_spell_rule(&card.name);
            if card.source_key.is_none() {
                card.source_key = Some(canonical_source_key(&card.name, matched_rule));
            }
            if let Some(rule) = matched_rule {
                if card.converts_to_school.is_none() {
                    card.converts_to_school = rule.converts_to_school;
                }
                if card.drain_ratio <= 0.0 && rule.drain_ratio > 0.0 {
                    card.drain_ratio = rule.drain_ratio;
                }
                if rule.is_aura {
                    card.is_aura = true;
                }
                if rule.is_global {
                    card.is_global = true;
                }
                if rule.is_buff_enchant {
                    card.is_buff_enchant = true;
                }
                if card.buff_percentage == 0.0 {
                    if let Some(buff) = rule.buff_override {
                        card.buff_percentage = buff;
                    }
                }
                if card.pierce <= 0.0 {
                    if let Some(pierce) = rule.pierce_override {
                        card.pierce = pierce;
                    }
                }
                if let Some(acc) = rule.accuracy_override {
                    if (card.accuracy - 1.0).abs() < 1e-6 {
                        card.accuracy = acc;
                    }
                }
            }
        }
    }
}

fn strip_origin_prefix(raw: &str) -> &str {
    let trimmed = raw.trim();
    for prefix in [
        "TC:",
        "tc:",
        "Item:",
        "item:",
        "Pet:",
        "pet:",
        "Enchanted:",
        "enchanted:",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    trimmed
}

fn origin_tag(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    if trimmed.starts_with("TC:") || trimmed.starts_with("tc:") {
        "tc:"
    } else if trimmed.starts_with("Item:") || trimmed.starts_with("item:") {
        "item:"
    } else if trimmed.starts_with("Pet:") || trimmed.starts_with("pet:") {
        "pet:"
    } else if trimmed.starts_with("Enchanted:") || trimmed.starts_with("enchanted:") {
        "enchanted:"
    } else {
        ""
    }
}

pub(crate) fn normalize_spell_stem(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Computes canonical stacking key preserving origin (`"tc:"`, `"item:"`, `"pet:"`, `"enchanted:"`)
/// because in Wizard101 a Treasure Card Fireblade (+40%) and Item Fireblade (+40%) stack with
/// a trained Fireblade (+35%), whereas two trained Fireblades do NOT stack.
pub fn canonical_source_key(raw_name: &str, rule: Option<&SoftcodedSpellRule>) -> String {
    let prefix = origin_tag(raw_name);
    let stem = rule
        .and_then(|r| r.source_group.clone())
        .unwrap_or_else(|| normalize_spell_stem(strip_origin_prefix(raw_name)));
    format!("{prefix}{stem}")
}

fn upsert_cheat(cheats: &mut Vec<BossCheatRule>, rule: BossCheatRule) {
    if let Some(existing) = cheats.iter_mut().find(|c| c.name == rule.name) {
        *existing = rule;
    } else {
        cheats.push(rule);
    }
}
