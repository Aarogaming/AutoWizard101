//! Measured totals from the wizard's equipment sheet, keyed by the spell's school.
//! Ratings are retained in their displayed units. They never imply a critical probability.
use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.combat.equipment-profile",
        inputs: &["equipment-sheet-totals"],
        outputs: &["bound-evaluator"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use super::{CombatCoachCard, CombatCoachSnapshot};
use crate::combat_turn_evaluator::{CombatTurnEvaluator, MagicSchool, SpellCardType};
use alloc::{collections::BTreeMap, string::String};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SchoolTotals {
    pub damage_percent: Option<u16>,
    pub armor_piercing_percent: Option<u16>,
    pub accuracy_percent: Option<u16>,
    pub resistance_percent: Option<u16>,
    pub critical_rating: Option<u32>,
    pub block_rating: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatProfile {
    pub wizard_id: Option<String>,
    pub gear_id: Option<String>,
    pub schools: BTreeMap<MagicSchool, SchoolTotals>,
    pub healing_in_percent: Option<u16>,
    pub healing_out_percent: Option<u16>,
    pub stun_resistance_percent: Option<u16>,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProfileMode {
    #[default]
    Bound,
    WhatIf,
}

impl CombatProfile {
    /// Apply a verified current loadout or an explicitly hypothetical offline comparison.
    pub fn evaluator_for(
        &self,
        evaluator: &CombatTurnEvaluator,
        snapshot: &CombatCoachSnapshot,
        current_gear: Option<&str>,
        mode: ProfileMode,
    ) -> Result<CombatTurnEvaluator, &'static str> {
        self.for_observed_hand(
            evaluator,
            &snapshot.context.wizard_id,
            &snapshot.hand,
            current_gear,
            mode,
        )
    }

    /// Apply the same binding when the observation supplies castability instead of numeric pip costs.
    pub fn for_observed_hand(
        &self,
        evaluator: &CombatTurnEvaluator,
        wizard_id: &str,
        hand: &[CombatCoachCard],
        current_gear: Option<&str>,
        mode: ProfileMode,
    ) -> Result<CombatTurnEvaluator, &'static str> {
        if mode == ProfileMode::Bound {
            if self.wizard_id.as_deref() != Some(wizard_id) || wizard_id.trim().is_empty() {
                return Err("Wizard profile does not match this hand");
            }
            let gear = self
                .gear_id
                .as_deref()
                .ok_or("Missing profile gear digest")?;
            if gear.len() != 64
                || !gear.bytes().all(|b| b.is_ascii_hexdigit())
                || !current_gear.is_some_and(|id| id.eq_ignore_ascii_case(gear))
            {
                return Err("Current equipped gear does not match this profile");
            }
        }
        if self.schools.is_empty() {
            return Err("Profile has no school totals");
        }
        for card in hand.iter().filter(|card| card.enabled) {
            if matches!(
                card.model.card_type,
                SpellCardType::DamageSingle
                    | SpellCardType::DamageAoE
                    | SpellCardType::DamageOverTime
            ) && !self.schools.get(&card.model.school).is_some_and(|row| {
                row.damage_percent.is_some() && row.armor_piercing_percent.is_some()
            }) {
                return Err("Missing damage or piercing for a playable attack's school");
            }
        }
        let mut result = evaluator.clone();
        result.sheet_totals.clone_from(&self.schools);
        Ok(result)
    }
}
