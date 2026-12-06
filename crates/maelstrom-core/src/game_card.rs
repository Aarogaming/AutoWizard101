//! Game-owned cards are immutable observations. Runtime job cards are separate authoring objects.
use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.cards.hand-ledger",
        inputs: &["card-observations", "enchantment-rule"],
        outputs: &["predicted-effect", "card-lineage"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, PartialEq, Eq)]
/// Immutable, revision-scoped variant supplied by a game adapter.
pub struct Definition<E> {
    pack_revision: String,
    spell_id: String,
    effect: E,
}

impl<E: Clone> Definition<E> {
    pub fn new(pack_revision: &str, spell_id: &str, effect: E) -> Self {
        Self {
            pack_revision: pack_revision.into(),
            spell_id: spell_id.into(),
            effect,
        }
    }
    pub fn spell_id(&self) -> &str {
        &self.spell_id
    }
    pub fn pack_revision(&self) -> &str {
        &self.pack_revision
    }
    pub fn effect(&self) -> &E {
        &self.effect
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
/// Adapter-issued occurrence identifier scoped to a hand.
pub struct InstanceId(pub u64);
#[derive(Clone, Debug)]
/// Inspectable occurrence with a fixed effective value and optional observed lineage.
pub struct Card<E> {
    definition: Arc<Definition<E>>,
    effect: E,
    parents: Option<(InstanceId, InstanceId)>,
}
impl<E: Clone> Card<E> {
    pub fn definition(&self) -> &Definition<E> {
        &self.definition
    }
    pub fn effect(&self) -> &E {
        &self.effect
    }
    /// The consumed modifier and target, in that order.
    pub fn parents(&self) -> Option<(InstanceId, InstanceId)> {
        self.parents
    }
}

/// One observed hand in one encounter. Spent instances remain inspectable for replay.
pub struct Hand<E> {
    cards: HashMap<InstanceId, Card<E>>,
    spent: HashSet<InstanceId>,
}
impl<E> Default for Hand<E> {
    fn default() -> Self {
        Self {
            cards: HashMap::new(),
            spent: HashSet::new(),
        }
    }
}
impl<E: Clone + PartialEq> Hand<E> {
    pub fn observe_base(
        &mut self,
        id: InstanceId,
        def: Arc<Definition<E>>,
    ) -> Result<(), &'static str> {
        if self.cards.contains_key(&id) {
            return Err("instance already present");
        }
        self.cards.insert(
            id,
            Card {
                effect: def.effect.clone(),
                definition: def,
                parents: None,
            },
        );
        Ok(())
    }
    pub fn inspect(&self, id: InstanceId) -> Option<&Card<E>> {
        self.cards.get(&id)
    }
    fn available(&self, id: InstanceId) -> Result<&Card<E>, &'static str> {
        if self.spent.contains(&id) {
            return Err("instance already spent");
        }
        self.inspect(id).ok_or("unknown instance")
    }
    /// Read-only forecast; changing hover or running the forecast spends nothing.
    pub fn predict(
        &self,
        modifier: InstanceId,
        target: InstanceId,
        rule: impl FnOnce(&Card<E>, &Card<E>) -> Option<E>,
    ) -> Result<E, &'static str> {
        let m = self.available(modifier)?;
        let t = self.available(target)?;
        if modifier == target || m.definition.pack_revision != t.definition.pack_revision {
            return Err("incompatible cards");
        }
        rule(m, t).ok_or("incompatible effects")
    }
    pub fn confirm_enchantment(
        &mut self,
        modifier: InstanceId,
        target: InstanceId,
        new_id: InstanceId,
        observed: E,
        rule: impl FnOnce(&Card<E>, &Card<E>) -> Option<E>,
    ) -> Result<(), &'static str> {
        if self.cards.contains_key(&new_id) {
            return Err("result instance already present");
        }
        if self.predict(modifier, target, rule)? != observed {
            return Err("observed effect differs");
        }
        let definition = Arc::clone(&self.available(target)?.definition);
        self.cards.insert(
            new_id,
            Card {
                definition,
                effect: observed,
                parents: Some((modifier, target)),
            },
        );
        self.spent.extend([modifier, target]);
        Ok(())
    }
    /// Only call for a verified application; selecting or hovering never produces this receipt.
    pub fn confirm_application(
        &mut self,
        id: InstanceId,
        recipient: u64,
    ) -> Result<(InstanceId, u64, E), &'static str> {
        let effect = self.available(id)?.effect.clone();
        self.spent.insert(id);
        Ok((id, recipient, effect))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Effect {
        Charm(u16),
        BoostCharm(u16),
    }

    fn sharpen(m: &Card<Effect>, t: &Card<Effect>) -> Option<Effect> {
        match (m.effect(), t.effect()) {
            (Effect::BoostCharm(n), Effect::Charm(base)) if t.parents().is_none() => {
                base.checked_add(*n).map(Effect::Charm)
            }
            _ => None,
        }
    }

    #[test]
    fn hovering_other_copy_cannot_move_the_enchant_or_spend_it_twice() {
        let blade = Arc::new(Definition::new(
            "fixture-v1",
            "Fireblade",
            Effect::Charm(35),
        ));
        let sharp = Arc::new(Definition::new(
            "fixture-v1",
            "Sharpened Blade",
            Effect::BoostCharm(10),
        ));
        let [a, b, m, result] = [1, 2, 3, 4].map(InstanceId);
        let mut hand = Hand::default();
        hand.observe_base(a, blade.clone()).unwrap();
        hand.observe_base(b, blade.clone()).unwrap();
        hand.observe_base(m, sharp).unwrap();
        assert_eq!(hand.predict(m, a, sharpen), Ok(Effect::Charm(45)));
        assert!(hand.inspect(result).is_none());
        assert!(hand
            .confirm_enchantment(m, a, result, Effect::Charm(40), sharpen)
            .is_err());
        assert_eq!(hand.inspect(b).unwrap().effect(), &Effect::Charm(35));
        hand.confirm_enchantment(m, a, result, Effect::Charm(45), sharpen)
            .unwrap();
        assert_eq!(hand.inspect(result).unwrap().parents(), Some((m, a)));
        assert_eq!(blade.effect(), &Effect::Charm(35));
        assert_eq!(hand.inspect(b).unwrap().effect(), blade.effect());
        assert!(hand
            .confirm_enchantment(m, b, InstanceId(5), Effect::Charm(45), sharpen)
            .is_err());
        assert_eq!(
            hand.confirm_application(result, 77),
            Ok((result, 77, Effect::Charm(45)))
        );
        assert!(hand.confirm_application(result, 77).is_err());
    }
}
