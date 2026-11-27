//! `combat_knowledge_pack`: Softcoded, game-pack-loadable combat knowledge rules.
//!
//! Supplies data-driven school resist/boost affinity matrices, spell semantic overrides
//! (School Prisms, Death Lifesteal Drains, Buff Enchants like *Sharpened Blade* / *Potent Trap*,
//! Personal Auras, Global Field bubbles, source stacking groups), and named Boss Cheat profiles.
//!
//! Designed to be loaded from `combat_knowledge.json` inside any onboarded game pack directory
//! and merged over `CombatKnowledgePack::w101_default()`, keeping tactical mechanics softcoded
//! rather than hardcoded in C# or evaluator branches.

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

        // Personal Star Auras
        for (aura_name, bonus) in [
            ("Frenzy", 0.40),
            ("Berserk", 0.30),
            ("Amplify", 0.15),
            ("Furnace", 0.25),
            ("Galvanic Field", 0.25),
            ("Reliquary", 0.25),
            ("Morganthe's Requiem", 0.25),
            ("Infallible", 0.0),
            ("Fortify", 0.15),
            ("Brace", 0.20),
        ] {
            spell_rules.push(SoftcodedSpellRule {
                spell_name: aura_name.to_string(),
                is_aura: true,
                buff_override: if bonus > 0.0 { Some(bonus) } else { None },
                pierce_override: if aura_name == "Infallible" {
                    Some(0.15)
                } else {
                    None
                },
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

        // Sample softcoded Boss Cheat Profiles (overridable/extensible via JSON)
        let boss_profiles = vec![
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
                *existing = boss;
            } else {
                self.boss_profiles.push(boss);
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
