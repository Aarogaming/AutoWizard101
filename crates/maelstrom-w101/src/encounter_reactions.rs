//! Offline PvE challenge predicates. Inputs are resolved events, not proposed casts.
//! Historical source scope and excluded interactions are documented in COMBAT-PVE-GROUNDING-01.

use maelstrom_core::data_service::{Capability, CapabilityProvider, ModuleRegistry};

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

/// Contract of `w101.combat.pve-challenge-predicates`: evaluate one resolved-event predicate.
pub struct EvaluateChallenge;

/// A resolved-event question; the caller supplies the evidence, nothing is proposed or cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChallengeQuery {
    /// Aphrodite II pollination, given whether the previous round hit a tendril.
    AphroditePollinates(Option<bool>),
    /// Death Shane's Vampire reaction to a heal.
    ShaneVampireTarget {
        /// Whether Death Shane is still alive.
        shane_alive: bool,
        /// Wizard responsible for the heal, if one resolved.
        healing_wizard: Option<usize>,
    },
}

/// The predicate's answer, matching the query variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChallengeAnswer {
    /// `None` means previous-round evidence was missing.
    Pollinates(Option<bool>),
    /// Wizard the Vampire reacts against, if any.
    VampireTarget(Option<usize>),
}

impl Capability for EvaluateChallenge {
    const ID: &'static str = "w101.combat.pve-challenge-predicates";
    type Request<'a> = ChallengeQuery;
    type Response = ChallengeAnswer;
}

/// Answers [`EvaluateChallenge`] with the pure predicates below.
pub struct ChallengePredicates;

impl CapabilityProvider<EvaluateChallenge> for ChallengePredicates {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, query: ChallengeQuery) -> ChallengeAnswer {
        match query {
            ChallengeQuery::AphroditePollinates(hit) => {
                ChallengeAnswer::Pollinates(aphrodite_pollinates(hit))
            }
            ChallengeQuery::ShaneVampireTarget {
                shane_alive,
                healing_wizard,
            } => ChallengeAnswer::VampireTarget(shane_vampire_target(shane_alive, healing_wizard)),
        }
    }
}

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

#[cfg(test)]
mod capability_tests {
    use super::*;

    #[test]
    fn capability_matches_the_plain_predicates() {
        let p = ChallengePredicates;
        assert_eq!(
            p.invoke(ChallengeQuery::AphroditePollinates(Some(false))),
            ChallengeAnswer::Pollinates(Some(true))
        );
        assert_eq!(
            p.invoke(ChallengeQuery::ShaneVampireTarget {
                shane_alive: true,
                healing_wizard: Some(2)
            }),
            ChallengeAnswer::VampireTarget(Some(2))
        );
    }
}
