//! `combat_deck_builder`: Lean, brick-proof Wizard101 combat deck synthesizer and tweaker.
//!
//! Builds and tweaks in-duel `DeckProfile`s (blades, feints, enchants, AoEs)
//! distinct from Maelstrom's automation `SpellbookFolio` job-card deck.

use maelstrom_core::goap::DeckProfileTag;

use crate::combat_turn_evaluator::SpellCardType;
use crate::deck_profile_manager::{
    starter_boss_feint_profile, starter_mob_aoe_profile, starter_school_prism_profile,
    DeckCardEntry, DeckProfile,
};
use crate::intent_decomposer::WizardProfile;

/// Synthesizes and tweaks in-duel Wizard101 `DeckProfile`s.
pub struct CombatDeckBuilder;

impl CombatDeckBuilder {
    /// Builds a lean combat `DeckProfile` tailored to `profile` and `tag`.
    pub fn build_for(profile: &WizardProfile, tag: DeckProfileTag) -> DeckProfile {
        match tag {
            DeckProfileTag::MobAoE => starter_mob_aoe_profile(profile.school),
            DeckProfileTag::BossFeint => starter_boss_feint_profile(profile.school),
            DeckProfileTag::SchoolPrism | DeckProfileTag::HealSupport => {
                starter_school_prism_profile(profile.school)
            }
        }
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
}
