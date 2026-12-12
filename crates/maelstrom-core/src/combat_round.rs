//! Deterministic effects for recorded or hypothetical rounds. A game pack supplies effect amounts and order.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.combat.round-effects",
        inputs: &["round-state", "pack-effects"],
        outputs: &["next-round-state"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::{collections::BTreeSet, string::String, vec::Vec};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Combatant {
    pub id: String,
    pub health: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScheduledDamage {
    pub id: String,
    pub target: String,
    pub total_remaining: u32,
    pub ticks_remaining: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoundState {
    pub round: u32,
    pub combatants: Vec<Combatant>,
    pub scheduled: Vec<ScheduledDamage>,
}

pub enum RoundEffect<'a> {
    Heal {
        target: &'a str,
        amount: u32,
        maximum: u32,
    },
    Damage {
        target: &'a str,
        amount: u32,
    },
    Schedule(ScheduledDamage),
    /// The caller supplies the tick amount and its position in the round order.
    Tick {
        id: &'a str,
        amount: u32,
    },
}

pub enum PlayerAction<'a> {
    Pass,
    Effects(&'a [RoundEffect<'a>]),
}

pub enum RoundRemainder<'a> {
    Unknown,
    /// Complete, ordered evidence or a declared model for the rest of the round.
    Supplied(&'a [RoundEffect<'a>]),
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundProgress {
    AwaitingRemainder,
    Advanced,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct RoundResult {
    pub state: RoundState,
    pub progress: RoundProgress,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RoundError {
    InvalidState,
    UnknownOrIncapacitatedActor,
    UnknownTarget,
    InvalidSchedule,
    InvalidTick,
    RoundOverflow,
}

/// Applies the known action to a copy. Unknown enemy actions and unresolved periodic effects
/// must stay unknown; the round advances only when the caller supplies a complete remainder.
pub fn resolve_round(
    initial: &RoundState,
    actor: &str,
    action: PlayerAction<'_>,
    remainder: RoundRemainder<'_>,
) -> Result<RoundResult, RoundError> {
    let mut subjects = BTreeSet::new();
    let mut schedules = BTreeSet::new();
    if initial.round == 0
        || initial
            .combatants
            .iter()
            .any(|subject| subject.id.is_empty() || !subjects.insert(subject.id.as_str()))
        || initial.scheduled.iter().any(|effect| {
            effect.id.is_empty()
                || effect.ticks_remaining == 0
                || !subjects.contains(effect.target.as_str())
                || !schedules.insert(effect.id.as_str())
        })
    {
        return Err(RoundError::InvalidState);
    }
    if !initial
        .combatants
        .iter()
        .any(|subject| subject.id == actor && subject.health.is_some_and(|health| health > 0))
    {
        return Err(RoundError::UnknownOrIncapacitatedActor);
    }

    let mut state = initial.clone();
    if let PlayerAction::Effects(effects) = action {
        apply(&mut state, effects)?;
    }
    let progress = match remainder {
        RoundRemainder::Unknown => RoundProgress::AwaitingRemainder,
        RoundRemainder::Supplied(effects) => {
            apply(&mut state, effects)?;
            state.round = state
                .round
                .checked_add(1)
                .ok_or(RoundError::RoundOverflow)?;
            RoundProgress::Advanced
        }
    };
    Ok(RoundResult { state, progress })
}

/// Evaluate both possible initiative orders for one action and a hypothetical incoming
/// loss. Losses are unattributed stress budgets; they are never canceled by defeating
/// a particular opponent. No periodic ticks are assumed before the next observation.
pub fn stress_action(
    initial: &RoundState,
    actor: &str,
    effects: &[RoundEffect<'_>],
    loss: u32,
) -> Result<[RoundState; 2], RoundError> {
    let stress = [RoundEffect::Damage {
        target: actor,
        amount: loss,
    }];
    let first = resolve_round(
        initial,
        actor,
        PlayerAction::Effects(effects),
        RoundRemainder::Supplied(&stress),
    )?
    .state;
    let mut late = resolve_round(
        initial,
        actor,
        PlayerAction::Effects(&stress),
        RoundRemainder::Unknown,
    )?
    .state;
    if late
        .combatants
        .iter()
        .any(|p| p.id == actor && p.health.is_some_and(|hp| hp > 0))
    {
        apply(&mut late, effects)?;
    }
    late.round = late.round.checked_add(1).ok_or(RoundError::RoundOverflow)?;
    Ok([first, late])
}

fn apply(state: &mut RoundState, effects: &[RoundEffect<'_>]) -> Result<(), RoundError> {
    for effect in effects {
        match effect {
            RoundEffect::Heal {
                target,
                amount,
                maximum,
            } => {
                let subject = state
                    .combatants
                    .iter_mut()
                    .find(|subject| subject.id == *target)
                    .ok_or(RoundError::UnknownTarget)?;
                if subject.health.is_some_and(|hp| hp > *maximum) {
                    return Err(RoundError::InvalidState);
                }
                subject.health = subject.health.map(|hp| {
                    if hp == 0 {
                        0
                    } else {
                        hp.saturating_add(*amount).min(*maximum)
                    }
                });
            }
            RoundEffect::Damage { target, amount } => {
                damage(&mut state.combatants, target, *amount)?
            }
            RoundEffect::Schedule(schedule) => {
                if schedule.id.is_empty()
                    || schedule.ticks_remaining == 0
                    || schedule.total_remaining == 0
                    || state
                        .scheduled
                        .iter()
                        .any(|effect| effect.id == schedule.id)
                {
                    return Err(RoundError::InvalidSchedule);
                }
                if !state
                    .combatants
                    .iter()
                    .any(|subject| subject.id == schedule.target)
                {
                    return Err(RoundError::UnknownTarget);
                }
                state.scheduled.push(schedule.clone());
            }
            RoundEffect::Tick { id, amount } => {
                let index = state
                    .scheduled
                    .iter()
                    .position(|effect| effect.id == *id)
                    .ok_or(RoundError::InvalidTick)?;
                let effect = &mut state.scheduled[index];
                if *amount > effect.total_remaining
                    || (effect.ticks_remaining == 1 && *amount != effect.total_remaining)
                {
                    return Err(RoundError::InvalidTick);
                }
                damage(&mut state.combatants, &effect.target, *amount)?;
                effect.total_remaining -= amount;
                effect.ticks_remaining -= 1;
                if effect.ticks_remaining == 0 {
                    state.scheduled.remove(index);
                }
            }
        }
    }
    Ok(())
}

fn damage(combatants: &mut [Combatant], target: &str, amount: u32) -> Result<(), RoundError> {
    let subject = combatants
        .iter_mut()
        .find(|subject| subject.id == target)
        .ok_or(RoundError::UnknownTarget)?;
    subject.health = subject.health.map(|health| health.saturating_sub(amount));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn example() -> RoundState {
        RoundState {
            round: 2,
            combatants: vec![
                Combatant {
                    id: "a".into(),
                    health: Some(50),
                },
                Combatant {
                    id: "b".into(),
                    health: Some(20),
                },
                Combatant {
                    id: "c".into(),
                    health: None,
                },
            ],
            scheduled: vec![],
        }
    }

    #[test]
    fn independent_pass_and_attack_branches_keep_the_round_open() {
        let initial = example();
        let attack = [
            RoundEffect::Damage {
                target: "b",
                amount: 8,
            },
            RoundEffect::Damage {
                target: "c",
                amount: 8,
            },
        ];
        let played = resolve_round(
            &initial,
            "a",
            PlayerAction::Effects(&attack),
            RoundRemainder::Unknown,
        )
        .unwrap();
        let pass =
            resolve_round(&initial, "a", PlayerAction::Pass, RoundRemainder::Unknown).unwrap();
        assert_eq!(pass.state, initial);
        assert_eq!(played.state.combatants[1].health, Some(12));
        assert_eq!(played.state.combatants[2].health, None);
        assert_eq!(played.state.round, 2);
        assert_eq!(played.progress, RoundProgress::AwaitingRemainder);
    }

    #[test]
    fn ticks_require_ordered_evidence_and_can_advance_a_complete_round() {
        let initial = example();
        let effect = [RoundEffect::Schedule(ScheduledDamage {
            id: "dot".into(),
            target: "b".into(),
            total_remaining: 9,
            ticks_remaining: 2,
        })];
        let played = resolve_round(
            &initial,
            "a",
            PlayerAction::Effects(&effect),
            RoundRemainder::Unknown,
        )
        .unwrap();
        assert_eq!(played.state.combatants[1].health, Some(20));
        let first_tick = [RoundEffect::Tick {
            id: "dot",
            amount: 4,
        }];
        let next = resolve_round(
            &played.state,
            "a",
            PlayerAction::Pass,
            RoundRemainder::Supplied(&first_tick),
        )
        .unwrap();
        assert_eq!(next.progress, RoundProgress::Advanced);
        assert_eq!(next.state.round, 3);
        assert_eq!(next.state.combatants[1].health, Some(16));
        assert_eq!(next.state.scheduled[0].total_remaining, 5);
        let invalid_tick = [RoundEffect::Tick {
            id: "dot",
            amount: 4,
        }];
        assert_eq!(
            resolve_round(
                &next.state,
                "a",
                PlayerAction::Pass,
                RoundRemainder::Supplied(&invalid_tick)
            ),
            Err(RoundError::InvalidTick)
        );
    }

    #[test]
    fn invalid_target_never_changes_the_supplied_state() {
        let initial = example();
        let cast = [
            RoundEffect::Damage {
                target: "b",
                amount: 50,
            },
            RoundEffect::Damage {
                target: "missing",
                amount: 1,
            },
        ];
        assert_eq!(
            resolve_round(
                &initial,
                "a",
                PlayerAction::Effects(&cast),
                RoundRemainder::Unknown
            ),
            Err(RoundError::UnknownTarget)
        );
        assert_eq!(initial.combatants[1].health, Some(20));
    }
}
