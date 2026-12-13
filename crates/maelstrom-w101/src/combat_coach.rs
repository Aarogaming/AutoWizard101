//! Read-only combat suggestions for a single observed planning turn.
//!
//! The caller binds a verified observation or replay to stable subjects. A
//! suggestion carries no input permission or click geometry.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.combat.coach-suggest",
        inputs: &["observed-turn", "caller-context"],
        outputs: &["card-suggestion"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

pub mod enchantment;
pub mod profile;

use crate::combat_turn_evaluator::{
    CombatCardCandidate, CombatDecision, CombatPips, CombatTurnEvaluator, CombatantState,
    SpellCardType,
};
use alloc::{collections::BTreeSet, string::String, vec::Vec};
use serde::{Deserialize, Serialize};

const MAX_AGE_MS: u64 = 1500;

/// Snapshot and observation coordinates use a single monotonic clock domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatCoachContext {
    pub snapshot_id: String,
    pub wizard_id: String,
    pub encounter_id: String,
    /// The observed duel round. A saved hand can be forecast without a numbered round.
    pub round: Option<u32>,
    pub observed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatCoachParticipant {
    pub subject_id: String,
    pub model: CombatantState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatCoachCard {
    pub subject_id: String,
    pub enabled: bool,
    pub model: CombatCardCandidate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatCoachSnapshot {
    pub context: CombatCoachContext,
    pub planning: bool,
    pub card_selected: bool,
    pub player: CombatCoachParticipant,
    pub enemies: Vec<CombatCoachParticipant>,
    pub hand: Vec<CombatCoachCard>,
    pub pips: CombatPips,
}

/// The identity and hand shared by live advice and saved planning evidence.
pub struct CombatCoachView<'a> {
    pub context: &'a CombatCoachContext,
    pub planning: bool,
    pub card_selected: bool,
    pub player: &'a CombatCoachParticipant,
    pub enemies: &'a [CombatCoachParticipant],
    pub hand: &'a [CombatCoachCard],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "subject_id", rename_all = "snake_case")]
pub enum CombatCoachTarget {
    Enemy(String),
    Caster(String),
    Ally(String),
    AllEnemies,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CombatCoachSuggestion {
    pub context: CombatCoachContext,
    pub actor_subject_id: String,
    pub card_subject_id: String,
    pub spell_name: String,
    pub rationale: String,
    pub target: CombatCoachTarget,
    pub estimated_damage: f64,
    pub modeled_finisher: bool,
}

impl CombatCoachSuggestion {
    /// A consumer refreshes when the observation, wizard, encounter or turn changes.
    pub fn is_current(&self, current: &CombatCoachSnapshot, now_ms: u64) -> bool {
        self.context.round.is_some_and(|round| round > 0)
            && self.context == current.context
            && current.planning
            && !current.card_selected
            && fresh(&current.context, now_ms)
            && self.actor_subject_id == current.player.subject_id
            && current.player.model.is_alive
            && current.hand.iter().any(|card| {
                card.enabled
                    && card.subject_id == self.card_subject_id
                    && card.model.name == self.spell_name
            })
            && match &self.target {
                // This snapshot has no party roster. Ally advice needs a fresh party review.
                CombatCoachTarget::Ally(_) => false,
                CombatCoachTarget::Caster(id) => id == &current.player.subject_id,
                CombatCoachTarget::Enemy(id) => current.enemies.iter().any(|enemy| {
                    &enemy.subject_id == id
                        && enemy.model.is_alive
                        && enemy.model.current_health > 0.0
                }),
                CombatCoachTarget::AllEnemies => current
                    .enemies
                    .iter()
                    .any(|enemy| enemy.model.is_alive && enemy.model.current_health > 0.0),
            }
    }
}

fn fresh(context: &CombatCoachContext, now_ms: u64) -> bool {
    now_ms
        .checked_sub(context.observed_ms)
        .is_some_and(|age| age <= MAX_AGE_MS)
}

fn valid_subject(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 128 && !id.chars().any(char::is_control)
}

fn valid_participant(member: &CombatCoachParticipant) -> bool {
    let model = &member.model;
    valid_subject(&member.subject_id)
        && model.current_health.is_finite()
        && model.max_health.is_finite()
        && model.max_health > 0.0
        && (0.0..=model.max_health).contains(&model.current_health)
        && model.school_resistance.is_finite()
        && model.critical_block_chance.is_finite()
        && model
            .blades
            .iter()
            .chain(&model.traps)
            .chain(&model.wards)
            .all(|v| v.is_finite())
}

fn unambiguous(snapshot: &CombatCoachView<'_>) -> bool {
    let mut subjects = BTreeSet::from([snapshot.player.subject_id.as_str()]);
    let mut seats = BTreeSet::from([snapshot.player.model.pedestal_index]);
    let mut slots = BTreeSet::new();
    snapshot.enemies.iter().all(|enemy| {
        valid_participant(enemy)
            && enemy.model.pedestal_index < 4
            && subjects.insert(enemy.subject_id.as_str())
            && seats.insert(enemy.model.pedestal_index)
    }) && snapshot.hand.iter().all(|card| {
        valid_subject(&card.subject_id)
            && valid_subject(&card.model.name)
            && card.model.slot_index < 16
            && subjects.insert(card.subject_id.as_str())
            && slots.insert(card.model.slot_index)
            && [
                card.model.base_damage,
                card.model.buff_percentage,
                card.model.heal_amount,
            ]
            .into_iter()
            .all(|v| v.is_finite() && v >= 0.0)
    })
}

/// Recommend a card with stable identities. A missing observation, pass, or
/// ambiguous subject produces no highlight. This function never runs input.
pub fn suggest_card(
    evaluator: &CombatTurnEvaluator,
    snapshot: &CombatCoachSnapshot,
    now_ms: u64,
) -> Option<CombatCoachSuggestion> {
    snapshot.context.round?;
    let view = CombatCoachView {
        context: &snapshot.context,
        planning: snapshot.planning,
        card_selected: snapshot.card_selected,
        player: &snapshot.player,
        enemies: &snapshot.enemies,
        hand: &snapshot.hand,
    };
    suggest(evaluator, &view, now_ms, Some(&snapshot.pips), None)
}

/// Evaluate a saved hand when only observed card enablement is known.
/// Numeric pip balances and costs are unnecessary on this path.
pub fn suggest_observed_card(
    evaluator: &CombatTurnEvaluator,
    snapshot: &CombatCoachView<'_>,
    now_ms: u64,
) -> Option<CombatCoachSuggestion> {
    suggest(evaluator, snapshot, now_ms, None, None)
}

/// Review confirmed friendly targets in the same observed planning hand. The
/// supplied slots identify cards whose observed effect permits a single ally.
pub fn suggest_observed_party_card(
    evaluator: &CombatTurnEvaluator,
    snapshot: &CombatCoachView<'_>,
    now_ms: u64,
    allies: &[CombatCoachParticipant],
    friendly_slots: &[usize],
) -> Option<CombatCoachSuggestion> {
    suggest(
        evaluator,
        snapshot,
        now_ms,
        None,
        Some((allies, friendly_slots)),
    )
}

fn suggest(
    evaluator: &CombatTurnEvaluator,
    snapshot: &CombatCoachView<'_>,
    now_ms: u64,
    pips: Option<&CombatPips>,
    party: Option<(&[CombatCoachParticipant], &[usize])>,
) -> Option<CombatCoachSuggestion> {
    let context = snapshot.context;
    let player = snapshot.player;
    if !snapshot.planning
        || snapshot.card_selected
        || !fresh(context, now_ms)
        || context.round == Some(0)
        || ![
            &context.snapshot_id,
            &context.wizard_id,
            &context.encounter_id,
        ]
        .into_iter()
        .all(|id| valid_subject(id))
        || !(1..=4).contains(&snapshot.enemies.len())
        || !(1..=16).contains(&snapshot.hand.len())
        || !valid_participant(player)
        || !(4..=7).contains(&player.model.pedestal_index)
        || !player.model.is_alive
        || player.model.current_health <= 0.0
        || evaluator.player_school != player.model.school
        || ![
            evaluator.gear_damage_multiplier,
            evaluator.critical_chance,
            evaluator.critical_damage_bonus,
        ]
        .into_iter()
        .all(f64::is_finite)
        || !unambiguous(snapshot)
    {
        return None;
    }

    let mut hand: Vec<_> = snapshot
        .hand
        .iter()
        .filter(|card| card.enabled && !card.model.is_pet_will_cast)
        .map(|card| card.model.clone())
        .collect();
    hand.sort_unstable_by_key(|card| card.slot_index);
    let mut enemies: Vec<_> = snapshot
        .enemies
        .iter()
        .map(|enemy| enemy.model.clone())
        .collect();
    enemies.sort_unstable_by_key(|enemy| enemy.pedestal_index);
    let options = match (party, pips) {
        (Some((allies, slots)), _) => {
            let mut seats = BTreeSet::from([player.model.pedestal_index]);
            let mut ids = BTreeSet::from([player.subject_id.as_str()]);
            ids.extend(snapshot.enemies.iter().map(|e| e.subject_id.as_str()));
            ids.extend(snapshot.hand.iter().map(|c| c.subject_id.as_str()));
            if allies.len() > 3
                || allies.iter().any(|a| {
                    !valid_participant(a)
                        || !(4..=7).contains(&a.model.pedestal_index)
                        || !seats.insert(a.model.pedestal_index)
                        || !ids.insert(a.subject_id.as_str())
                })
            {
                return None;
            }
            let models: Vec<_> = allies.iter().map(|ally| ally.model.clone()).collect();
            evaluator.evaluate_party_recovery(&hand, &player.model, &enemies, &models, slots)
        }
        (None, Some(pips)) => evaluator.evaluate_all_options(pips, &hand, &player.model, &enemies),
        (None, None) => evaluator.evaluate_observed_options(&hand, &player.model, &enemies),
    };
    let top = options.into_iter().next()?;
    let CombatDecision::PlayCard {
        slot_index,
        target_index,
        spell_name,
        estimated_damage,
        is_lethal,
        ..
    } = top.decision
    else {
        return None;
    };
    if !estimated_damage.is_finite() || estimated_damage < 0.0 {
        return None;
    }
    let card = snapshot
        .hand
        .iter()
        .find(|card| card.model.slot_index == slot_index)?;
    let target = match card.model.card_type {
        SpellCardType::DamageAoE => CombatCoachTarget::AllEnemies,
        SpellCardType::HealSelf if target_index != player.model.pedestal_index => {
            let ally = party?
                .0
                .iter()
                .find(|a| a.model.pedestal_index == target_index)?;
            CombatCoachTarget::Ally(ally.subject_id.clone())
        }
        SpellCardType::BladeSelf | SpellCardType::HealSelf | SpellCardType::ShieldSelf => {
            CombatCoachTarget::Caster(player.subject_id.clone())
        }
        SpellCardType::DamageSingle | SpellCardType::DamageOverTime | SpellCardType::TrapEnemy => {
            let enemy = snapshot.enemies.iter().find(|enemy| {
                enemy.model.pedestal_index == target_index
                    && enemy.model.is_alive
                    && enemy.model.current_health > 0.0
            })?;
            CombatCoachTarget::Enemy(enemy.subject_id.clone())
        }
        SpellCardType::EnchantDamage => return None,
    };
    Some(CombatCoachSuggestion {
        context: context.clone(),
        actor_subject_id: player.subject_id.clone(),
        card_subject_id: card.subject_id.clone(),
        spell_name,
        rationale: top.rationale,
        target,
        estimated_damage,
        modeled_finisher: is_lethal,
    })
}
