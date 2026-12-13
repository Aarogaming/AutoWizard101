//! Read-only coaching for an enchantment applied to a card in hand.
//! Keep a plan only within one uninterrupted planning window of one encounter.
use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.combat.enchant-plan",
        inputs: &["hand-cards", "planning-window"],
        outputs: &["enchantment-plan"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::{collections::BTreeSet, vec::Vec};
use serde::Deserialize;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandCard {
    pub spell_id: u64,
    pub template_id: u64,
    pub enchantment_id: Option<u64>,
    pub castable_candidate: Option<bool>,
    pub grayed_candidate: Option<bool>,
    pub treasure: Option<bool>,
    pub effects: Vec<HandEffect>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandEffect {
    pub effect_type: u32,
    pub parameter: i32,
    pub school_id: u64,
    pub target: u32,
}

impl HandCard {
    fn playable(&self) -> bool {
        self.castable_candidate == Some(true) && self.grayed_candidate == Some(false)
    }
    fn effect(&self, kind: u32) -> Option<&HandEffect> {
        let [effect] = self.effects.as_slice() else {
            return None;
        };
        (effect.effect_type == kind).then_some(effect)
    }
}

/// A catalog-backed additive modifier for a single-effect spell.
#[derive(Clone, Copy)]
pub struct EnchantmentRecipe {
    pub modifier_template: u64,
    pub base_template: u64,
    pub modifier_effect: u32,
    pub base_effect: u32,
}

pub const SHARPEN_FIREBLADE: EnchantmentRecipe = EnchantmentRecipe {
    modifier_template: 966810308,
    base_template: 603748810,
    modifier_effect: 60,
    base_effect: 28,
};

fn identities(hand: &[HandCard]) -> Option<BTreeSet<u64>> {
    let ids: BTreeSet<_> = hand.iter().map(|card| card.spell_id).collect();
    (ids.len() == hand.len() && !ids.contains(&0)).then_some(ids)
}

pub struct EnchantmentPlan {
    pub modifier_id: u64,
    pub target_card_id: u64,
    pub expected_parameter: i32,
    recipe: EnchantmentRecipe,
    school: u64,
    target: u32,
    treasure: bool,
    before: BTreeSet<u64>,
}

impl EnchantmentRecipe {
    /// Equivalent playable copies are ordered by instance ID, independent of UI order.
    pub fn plan(self, hand: &[HandCard]) -> Option<EnchantmentPlan> {
        let before = identities(hand)?;
        let pick = |template, kind| {
            hand.iter()
                .filter(|c| {
                    c.playable()
                        && c.template_id == template
                        && c.enchantment_id == Some(0)
                        && c.effect(kind).is_some()
                })
                .min_by_key(|c| c.spell_id)
        };
        let modifier = pick(self.modifier_template, self.modifier_effect)?;
        let base = pick(self.base_template, self.base_effect)?;
        let effect = base.effect(self.base_effect)?;
        let delta = modifier.effect(self.modifier_effect)?.parameter;
        if modifier.spell_id == base.spell_id || delta <= 0 {
            return None;
        }
        Some(EnchantmentPlan {
            modifier_id: modifier.spell_id,
            target_card_id: base.spell_id,
            expected_parameter: effect.parameter.checked_add(delta)?,
            recipe: self,
            school: effect.school_id,
            target: effect.target,
            treasure: base.treasure?,
            before,
        })
    }
}

impl EnchantmentPlan {
    /// Whether the source hand is still intact while its UI selection changes.
    pub fn awaiting_result(&self, hand: &[HandCard]) -> bool {
        identities(hand).as_ref() == Some(&self.before)
    }

    /// Read back the replacement instance before proposing it as the card to cast.
    /// Every uninvolved copy must survive the change of hand.
    pub fn verified_result<'a>(&self, hand: &'a [HandCard]) -> Option<&'a HandCard> {
        let ids = identities(hand)?;
        if ids.len().checked_add(1)? != self.before.len()
            || ids.contains(&self.modifier_id)
            || ids.contains(&self.target_card_id)
            || self.before.difference(&ids).count() != 2
        {
            return None;
        }
        let result = hand.iter().find(|c| !self.before.contains(&c.spell_id))?;
        let effect = result.effect(self.recipe.base_effect)?;
        (result.playable()
            && result.template_id == self.recipe.base_template
            && result.enchantment_id == Some(self.recipe.modifier_template)
            && result.treasure == Some(self.treasure)
            && effect.school_id == self.school
            && effect.target == self.target
            && effect.parameter == self.expected_parameter)
            .then_some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn card(id: u64, template: u64, kind: u32, parameter: i32) -> HandCard {
        HandCard {
            spell_id: id,
            template_id: template,
            enchantment_id: Some(0),
            castable_candidate: Some(true),
            grayed_candidate: Some(false),
            treasure: Some(false),
            effects: vec![HandEffect {
                effect_type: kind,
                parameter,
                school_id: 5,
                target: 9,
            }],
        }
    }

    #[test]
    fn alternate_recipe_and_reordered_duplicates() {
        let recipe = EnchantmentRecipe {
            modifier_template: 11,
            base_template: 12,
            modifier_effect: 90,
            base_effect: 91,
        };
        let modifier = card(1, 11, 90, 15);
        let base = card(2, 12, 91, 20);
        let twin = card(3, 12, 91, 20);
        let before = [twin.clone(), modifier, base.clone()];
        let plan = recipe.plan(&before).unwrap();
        assert_eq!((plan.modifier_id, plan.target_card_id), (1, 2));
        assert!(plan.awaiting_result(&before));
        assert!(plan.verified_result(&before).is_none());
        let mut result = card(4, 12, 91, 35);
        result.enchantment_id = Some(11);
        assert_eq!(
            plan.verified_result(&[result.clone(), twin.clone()])
                .unwrap()
                .spell_id,
            4
        );
        assert!(plan.verified_result(&[result.clone(), base]).is_none());
        for (parameter, enchant, enabled) in [
            (20, Some(11), Some(true)),
            (35, Some(10), Some(true)),
            (35, Some(11), None),
        ] {
            result.effects[0].parameter = parameter;
            result.enchantment_id = enchant;
            result.castable_candidate = enabled;
            assert!(plan
                .verified_result(&[twin.clone(), result.clone()])
                .is_none());
        }
    }
}
