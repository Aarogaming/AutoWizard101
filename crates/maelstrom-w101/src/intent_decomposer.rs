//! `intent_decomposer`: High-level intent decomposition gated by `WizardProfile` qualifications.
//!
//! Translates high-level goals (e.g. `GoalIntent::CollectAmber`) into unlocked,
//! profile-qualified `PrimitiveCommand` sequences.

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::primitives::{InteractFilter, PathTarget, PrimitiveCommand};

use crate::bazaar_and_crafting_orchestrator::CrafterRank;
use crate::combat_turn_evaluator::MagicSchool;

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
}
