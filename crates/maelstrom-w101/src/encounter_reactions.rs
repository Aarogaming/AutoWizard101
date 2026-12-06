//! Offline PvE challenge predicates. Inputs are resolved events, not proposed casts.
//! Historical source scope and excluded interactions are documented in COMBAT-PVE-GROUNDING-01.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.combat.pve-challenge-predicates",
        inputs: &["resolved-combat-events"],
        outputs: &["challenge-verdict"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Aphrodite II's opening pollination check for rounds after the first.
/// None distinguishes missing previous-round evidence from a confirmed round without a hit.
pub fn aphrodite_pollinates(previous_round_hit_a_tendril: Option<bool>) -> Option<bool> {
    previous_round_hit_a_tendril.map(|hit| !hit)
}

/// Reaction to a resolved heal in the Upper Halls Death Shane encounter.
/// The caller supplies the responsible wizard, including the owner of a healing pet.
/// The Vampire's damage and healing remain separate, unresolved effects.
pub fn shane_vampire_target(shane_alive: bool, healing_wizard: Option<usize>) -> Option<usize> {
    if shane_alive {
        healing_wizard
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_turn_evaluator::*;

    #[test]
    fn aphrodite_hit_credit_expires_after_one_round() {
        let rounds = [Some(true), Some(false), None, Some(true)];
        assert_eq!(
            rounds.map(aphrodite_pollinates),
            [Some(false), Some(true), None, Some(false)]
        );
    }

    #[test]
    fn death_shane_reacts_to_the_coachs_emergency_heal() {
        let luke = CombatantState::new(4, "Luke", MagicSchool::Fire, 100.0).with_max_health(500.0);
        let shane = CombatantState::new(0, "Death Shane", MagicSchool::Death, 2000.0);
        let heal =
            CombatCardCandidate::new(0, "Pixie", MagicSchool::Life, 2, SpellCardType::HealSelf)
                .with_heal(400.0);
        let decision = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).evaluate_turn(
            &CombatPips::new(2, 0, 0),
            &[heal],
            &luke,
            &[shane],
        );
        let CombatDecision::PlayCard { target_index, .. } = decision else {
            panic!("expected emergency heal")
        };
        assert_eq!(target_index, 4);
        // Branch where the proposed heal actually resolves.
        assert_eq!(shane_vampire_target(true, Some(4)), Some(4));
        assert_eq!(shane_vampire_target(false, Some(4)), None);
        assert_eq!(shane_vampire_target(true, None), None);
    }
}
