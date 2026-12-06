//! `deck_profile_manager`: Autonomous combat deck profile supervisor and dynamic switcher.
//!
//! Manages combat deck loadouts and safe-zone profile swapping:
//! 1. Evaluates incoming quest targets, boss classifications, and enemy school affinities to
//!    select optimal deck archetypes (`MobAoE`, `BossFeint`, `SchoolPrism`, `HealSupport`).
//! 2. Enforces critical in-game safety invariants: deck changes are strictly blocked once in combat
//!    (`BlockedInCombat`) and suppressed while near aggressive roaming mobs (`BlockedUnsafe`).
//! 3. Maintains structured deck candidate cards for synchronization with `CombatSessionOrchestrator`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.deck.profile-select",
        inputs: &["quest-target", "enemy-school", "zone-safety"],
        outputs: &["deck-swap-decision", "card-candidates"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Intent,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::goap::DeckProfileTag;
use maelstrom_core::InputEvent;

use crate::combat_turn_evaluator::{
    CombatCardCandidate, DeckRemainingEntry, MagicSchool, SpellCardType,
};
use crate::quest_interpreter::W101QuestFact;

/// Individual card configuration within a deck profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckCardEntry {
    pub name: String,
    pub school: MagicSchool,
    pub card_type: SpellCardType,
    pub copies: u32,
    pub pip_cost: u32,
    pub base_damage: f64,
    pub buff_percentage: f64,
    pub heal_amount: f64,
    pub is_treasure_card: bool,
}

impl DeckCardEntry {
    pub fn new(
        name: impl Into<String>,
        school: MagicSchool,
        card_type: SpellCardType,
        copies: u32,
        pip_cost: u32,
    ) -> Self {
        Self {
            name: name.into(),
            school,
            card_type,
            copies,
            pip_cost,
            base_damage: 0.0,
            buff_percentage: 0.0,
            heal_amount: 0.0,
            is_treasure_card: false,
        }
    }

    pub fn with_damage(mut self, damage: f64) -> Self {
        self.base_damage = damage;
        self
    }

    pub fn with_buff(mut self, buff: f64) -> Self {
        self.buff_percentage = buff;
        self
    }

    pub fn with_heal(mut self, heal: f64) -> Self {
        self.heal_amount = heal;
        self
    }

    pub fn as_treasure_card(mut self) -> Self {
        self.is_treasure_card = true;
        self
    }
}

/// A structured deck profile containing main deck and sideboard configurations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckProfile {
    pub tag: DeckProfileTag,
    pub name: String,
    pub school: MagicSchool,
    pub main_deck: Vec<DeckCardEntry>,
    pub sideboard: Vec<DeckCardEntry>,
    pub max_deck_size: usize,
}

impl DeckProfile {
    pub fn new(tag: DeckProfileTag, name: impl Into<String>, school: MagicSchool) -> Self {
        Self {
            tag,
            name: name.into(),
            school,
            main_deck: Vec::new(),
            sideboard: Vec::new(),
            max_deck_size: 64,
        }
    }

    pub fn with_card(mut self, card: DeckCardEntry) -> Self {
        if card.is_treasure_card {
            self.sideboard.push(card);
        } else {
            self.main_deck.push(card);
        }
        self
    }

    pub fn with_main_deck(mut self, cards: Vec<DeckCardEntry>) -> Self {
        self.main_deck = cards;
        self
    }

    pub fn with_sideboard(mut self, cards: Vec<DeckCardEntry>) -> Self {
        self.sideboard = cards;
        self
    }

    pub fn total_main_copies(&self) -> u32 {
        self.main_deck.iter().map(|c| c.copies).sum()
    }

    pub fn total_sideboard_copies(&self) -> u32 {
        self.sideboard.iter().map(|c| c.copies).sum()
    }

    /// Converts main deck entries into concrete `CombatCardCandidate`s for combat evaluation.
    pub fn to_candidate_cards(&self) -> Vec<CombatCardCandidate> {
        let mut candidates = Vec::new();
        let mut slot_index = 0;

        for entry in &self.main_deck {
            for _ in 0..entry.copies {
                let mut card = CombatCardCandidate::new(
                    slot_index,
                    entry.name.clone(),
                    entry.school,
                    entry.pip_cost,
                    entry.card_type,
                );
                card.base_damage = entry.base_damage;
                card.buff_percentage = entry.buff_percentage;
                card.heal_amount = entry.heal_amount;
                candidates.push(card);
                slot_index += 1;
            }
        }

        candidates
    }

    /// Computes remaining draw-pile entries after subtracting cards currently in `hand` and `spent_names`.
    pub fn remaining_after(
        &self,
        hand: &[CombatCardCandidate],
        spent_names: &[&str],
    ) -> Vec<DeckRemainingEntry> {
        let mut remaining = Vec::new();
        for entry in &self.main_deck {
            let in_hand = hand
                .iter()
                .filter(|c| c.name.eq_ignore_ascii_case(&entry.name))
                .count() as u32;
            let spent = spent_names
                .iter()
                .filter(|n| n.eq_ignore_ascii_case(&entry.name))
                .count() as u32;
            let left = entry.copies.saturating_sub(in_hand + spent);
            if left > 0 {
                remaining.push(DeckRemainingEntry {
                    card_type: entry.card_type,
                    copies: left,
                    base_damage: entry.base_damage,
                    pip_cost: entry.pip_cost,
                });
            }
        }
        remaining
    }
}

/// Creates a canonical starter Mob AoE deck profile.
pub fn starter_mob_aoe_profile(school: MagicSchool) -> DeckProfile {
    DeckProfile::new(DeckProfileTag::MobAoE, "Starter Mob AoE", school)
        .with_card(
            DeckCardEntry::new("Firecat", school, SpellCardType::DamageSingle, 3, 1)
                .with_damage(100.0),
        )
        .with_card(
            DeckCardEntry::new("Fire Blade", school, SpellCardType::BladeSelf, 2, 0)
                .with_buff(0.35),
        )
        .with_card(
            DeckCardEntry::new("Pixie", MagicSchool::Life, SpellCardType::HealSelf, 1, 2)
                .with_heal(400.0),
        )
}

/// Creates a canonical starter Boss Feint deck profile.
pub fn starter_boss_feint_profile(school: MagicSchool) -> DeckProfile {
    DeckProfile::new(DeckProfileTag::BossFeint, "Starter Boss Feint", school)
        .with_card(
            DeckCardEntry::new("Sunbird", school, SpellCardType::DamageSingle, 2, 3)
                .with_damage(325.0),
        )
        .with_card(
            DeckCardEntry::new("Fire Blade", school, SpellCardType::BladeSelf, 2, 0)
                .with_buff(0.35),
        )
        .with_card(
            DeckCardEntry::new("Fire Trap", school, SpellCardType::TrapEnemy, 2, 0).with_buff(0.30),
        )
        .with_card(
            DeckCardEntry::new("Pixie", MagicSchool::Life, SpellCardType::HealSelf, 2, 2)
                .with_heal(400.0),
        )
}

/// Creates a canonical starter School Prism deck profile.
pub fn starter_school_prism_profile(school: MagicSchool) -> DeckProfile {
    DeckProfile::new(DeckProfileTag::SchoolPrism, "Starter School Prism", school)
        .with_card(
            DeckCardEntry::new("Fire Prism", school, SpellCardType::TrapEnemy, 2, 0).with_buff(0.0),
        )
        .with_card(
            DeckCardEntry::new("Fire Blade", school, SpellCardType::BladeSelf, 2, 0)
                .with_buff(0.35),
        )
        .with_card(
            DeckCardEntry::new("Sunbird", school, SpellCardType::DamageSingle, 2, 3)
                .with_damage(325.0),
        )
}

/// Configuration settings for the deck profile supervisor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckProfileConfig {
    /// Virtual key code emitted to open spellbook/deck editor or trigger quick deck swap (default: 0x50 = 'P' key).
    pub deck_swap_key_code: u32,
    /// Whether deck profile swapping requires freedom from nearby roaming mob hazards (default: true).
    pub require_safe_from_mobs: bool,
    /// Whether deck profiles automatically evaluate and switch when setting quest targets (default: true).
    pub auto_switch_on_quest: bool,
}

impl Default for DeckProfileConfig {
    fn default() -> Self {
        Self {
            deck_swap_key_code: 0x50, // 'P' key
            require_safe_from_mobs: true,
            auto_switch_on_quest: true,
        }
    }
}

/// Result of evaluating a deck profile switch.
#[derive(Debug, Clone, PartialEq)]
pub enum DeckSwapDecision {
    /// Active profile already matches the required archetype; no action taken.
    None,
    /// Deck profile successfully switched in a safe zone.
    SwapExecuted {
        previous_profile: DeckProfileTag,
        new_profile: DeckProfileTag,
        events: Vec<InputEvent>,
    },
    /// Deck switch rejected because character is currently engaged in turn-based combat.
    BlockedInCombat,
    /// Deck switch rejected because aggressive roaming mob hazards are within evasion radius.
    BlockedUnsafe,
    /// Required deck profile tag is not registered in the manager.
    ProfileNotRegistered(DeckProfileTag),
}

/// Autonomous deck profile supervisor coordinating archetype recommendation and safe-zone switching.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckProfileManager {
    config: DeckProfileConfig,
    profiles: Vec<DeckProfile>,
    active_profile_tag: DeckProfileTag,
    swaps_completed: u32,
}

impl Default for DeckProfileManager {
    fn default() -> Self {
        Self::new(DeckProfileConfig::default(), DeckProfileTag::MobAoE)
    }
}

impl DeckProfileManager {
    /// Creates a new `DeckProfileManager` with specified configuration and initial profile.
    pub fn new(config: DeckProfileConfig, initial_tag: DeckProfileTag) -> Self {
        Self {
            config,
            profiles: Vec::new(),
            active_profile_tag: initial_tag,
            swaps_completed: 0,
        }
    }

    /// Creates a manager populated with canonical Wizard City starter profiles for the given school.
    pub fn with_starter_profiles(school: MagicSchool) -> Self {
        let mut mgr = Self::new(DeckProfileConfig::default(), DeckProfileTag::MobAoE);
        mgr.register_profile(starter_mob_aoe_profile(school));
        mgr.register_profile(starter_boss_feint_profile(school));
        mgr.register_profile(starter_school_prism_profile(school));
        mgr
    }

    #[inline]
    pub fn config(&self) -> &DeckProfileConfig {
        &self.config
    }

    #[inline]
    pub fn active_profile_tag(&self) -> DeckProfileTag {
        self.active_profile_tag
    }

    #[inline]
    pub fn swaps_completed(&self) -> u32 {
        self.swaps_completed
    }

    pub fn register_profile(&mut self, profile: DeckProfile) {
        if let Some(pos) = self.profiles.iter().position(|p| p.tag == profile.tag) {
            self.profiles[pos] = profile;
        } else {
            self.profiles.push(profile);
        }
    }

    pub fn get_profile(&self, tag: DeckProfileTag) -> Option<&DeckProfile> {
        self.profiles.iter().find(|p| p.tag == tag)
    }

    pub fn active_profile(&self) -> Option<&DeckProfile> {
        self.get_profile(self.active_profile_tag)
    }

    /// Classifies an entity/objective target to recommend the most effective combat deck archetype.
    pub fn recommend_profile_for_target(
        &self,
        target_name: &str,
        is_boss: bool,
        player_school: MagicSchool,
        enemy_school: Option<MagicSchool>,
    ) -> DeckProfileTag {
        // 1. Same-school resistance counter: SchoolPrism
        if let Some(school) = enemy_school {
            if school == player_school {
                return DeckProfileTag::SchoolPrism;
            }
        }

        // 2. Boss or high-health single target: BossFeint
        if is_boss || is_known_boss(target_name) {
            return DeckProfileTag::BossFeint;
        }

        // 3. Standard street mobs: MobAoE
        DeckProfileTag::MobAoE
    }

    /// Evaluates quest fact to recommend the optimal deck profile.
    pub fn recommend_for_quest(
        &self,
        fact: &W101QuestFact,
        player_school: MagicSchool,
    ) -> DeckProfileTag {
        let target = fact.world_target();
        let is_boss = is_known_boss(target);
        self.recommend_profile_for_target(target, is_boss, player_school, None)
    }

    /// Attempts to switch the active deck profile, enforcing combat and mob hazard safety invariants.
    pub fn evaluate_and_switch(
        &mut self,
        target_tag: DeckProfileTag,
        in_combat: bool,
        safe_from_mobs: bool,
    ) -> DeckSwapDecision {
        if self.active_profile_tag == target_tag {
            return DeckSwapDecision::None;
        }

        // Invariant 1: Deck changes are strictly prohibited during combat
        if in_combat {
            return DeckSwapDecision::BlockedInCombat;
        }

        // Invariant 2: Deck changes require safety from roaming mob aggro
        if self.config.require_safe_from_mobs && !safe_from_mobs {
            return DeckSwapDecision::BlockedUnsafe;
        }

        // Invariant 3: Target profile must be registered
        if self.get_profile(target_tag).is_none() {
            return DeckSwapDecision::ProfileNotRegistered(target_tag);
        }

        let previous = self.active_profile_tag;
        self.active_profile_tag = target_tag;
        self.swaps_completed += 1;

        // Emit deck switch shortcut pulse
        let events = vec![
            InputEvent::KeyDown {
                key_code: self.config.deck_swap_key_code,
            },
            InputEvent::Sleep { duration_ms: 100 },
            InputEvent::KeyUp {
                key_code: self.config.deck_swap_key_code,
            },
        ];

        DeckSwapDecision::SwapExecuted {
            previous_profile: previous,
            new_profile: target_tag,
            events,
        }
    }
}

/// Helper function identifying canonical bosses across Wizard City.
fn is_known_boss(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "rattlebones"
            | "lord nightshade"
            | "nightshade"
            | "lady blackhope"
            | "foulgaze"
            | "baron rotunda"
            | "golem tower"
            | "general akilles"
            | "alicia swiftriver"
            | "kraken"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deck_profile_creation_and_candidates() {
        let profile = starter_mob_aoe_profile(MagicSchool::Fire);
        assert_eq!(profile.tag, DeckProfileTag::MobAoE);
        assert_eq!(profile.total_main_copies(), 6);

        let candidates = profile.to_candidate_cards();
        assert_eq!(candidates.len(), 6);
        assert_eq!(candidates[0].name, "Firecat");
        assert_eq!(candidates[3].name, "Fire Blade");
        assert_eq!(candidates[5].name, "Pixie");
    }

    #[test]
    fn test_deck_recommendation_logic() {
        let mgr = DeckProfileManager::with_starter_profiles(MagicSchool::Fire);

        // Regular street mob -> MobAoE
        assert_eq!(
            mgr.recommend_profile_for_target("Lost Souls", false, MagicSchool::Fire, None),
            DeckProfileTag::MobAoE
        );

        // Known boss -> BossFeint
        assert_eq!(
            mgr.recommend_profile_for_target("Rattlebones", true, MagicSchool::Fire, None),
            DeckProfileTag::BossFeint
        );

        // Same-school Fire enemy against Fire player -> SchoolPrism
        assert_eq!(
            mgr.recommend_profile_for_target(
                "Fire Elf",
                false,
                MagicSchool::Fire,
                Some(MagicSchool::Fire)
            ),
            DeckProfileTag::SchoolPrism
        );
    }

    #[test]
    fn test_safe_zone_switching_and_safety_invariants() {
        let mut mgr = DeckProfileManager::with_starter_profiles(MagicSchool::Fire);
        assert_eq!(mgr.active_profile_tag(), DeckProfileTag::MobAoE);

        // 1. In combat -> blocked
        let res_combat = mgr.evaluate_and_switch(DeckProfileTag::BossFeint, true, true);
        assert_eq!(res_combat, DeckSwapDecision::BlockedInCombat);
        assert_eq!(mgr.active_profile_tag(), DeckProfileTag::MobAoE);

        // 2. Unsafe from mobs -> blocked
        let res_unsafe = mgr.evaluate_and_switch(DeckProfileTag::BossFeint, false, false);
        assert_eq!(res_unsafe, DeckSwapDecision::BlockedUnsafe);
        assert_eq!(mgr.active_profile_tag(), DeckProfileTag::MobAoE);

        // 3. Safe zone -> swap succeeds and emits key events
        let res_safe = mgr.evaluate_and_switch(DeckProfileTag::BossFeint, false, true);
        match res_safe {
            DeckSwapDecision::SwapExecuted {
                previous_profile,
                new_profile,
                events,
            } => {
                assert_eq!(previous_profile, DeckProfileTag::MobAoE);
                assert_eq!(new_profile, DeckProfileTag::BossFeint);
                assert_eq!(events.len(), 3);
            }
            _ => panic!("Expected SwapExecuted, got {:?}", res_safe),
        }

        assert_eq!(mgr.active_profile_tag(), DeckProfileTag::BossFeint);
        assert_eq!(mgr.swaps_completed(), 1);

        // 4. Redundant swap -> None
        let res_redundant = mgr.evaluate_and_switch(DeckProfileTag::BossFeint, false, true);
        assert_eq!(res_redundant, DeckSwapDecision::None);
    }
}
