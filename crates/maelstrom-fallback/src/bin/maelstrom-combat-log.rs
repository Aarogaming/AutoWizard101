//! Read-only projection of hash-pinned Wizard101 replay evidence. Invoked by the native scheduler.

#[path = "combat_log/party.rs"]
mod party;

#[path = "combat_log/scenarios.rs"]
mod scenarios;

use maelstrom_core::combat_round::{
    resolve_round, Combatant, PlayerAction, RoundEffect, RoundRemainder, RoundState,
    ScheduledDamage,
};
use maelstrom_w101::combat_coach::profile::{CombatProfile, ProfileMode};
use maelstrom_w101::combat_coach::{
    suggest_observed_card, suggest_observed_party_card, CombatCoachCard, CombatCoachContext,
    CombatCoachParticipant, CombatCoachTarget, CombatCoachView,
};
use maelstrom_w101::combat_turn_evaluator::{
    CombatCardCandidate, CombatPips, CombatTurnEvaluator, CombatantState, MagicSchool,
    PeriodicEffect, SpellCardType,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeSet, error::Error, fs::File, io::Read as _};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Read {
    #[serde(skip)]
    reviewed_party_actor: Option<usize>,
    target: Value,
    gear_id: Option<String>,
    observed_utc_ticks: u64,
    cleanup_confirmed: bool,
    combat_context: Context,
    selection_prompt: Option<SelectionPrompt>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SelectionPrompt {
    mode: String,
    duel: String,
    round: u32,
    wizard: String,
    tree_utc_ticks: u64,
    frame_utc_ticks: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Context {
    planning_visible: bool,
    hand_visible: bool,
    duel_candidates: Duel,
    field_candidates: Fields,
    controls: Vec<Control>,
    #[serde(skip)]
    screen_allows_choice: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Duel {
    #[serde(rename = "DuelId")]
    id: String,
    status: String,
    phase: String,
    #[serde(rename = "Round")]
    observed_round: Option<u32>,
    // Set during parsing from the duel read or a matching saved party hand.
    #[serde(skip)]
    round: Option<u32>,
    participant_owner_ids: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Fields {
    cards: Vec<Card>,
    participants: Vec<Participant>,
    selected_card: Option<Value>,
    rejected: Option<Vec<Value>>,
    participant_identities: Option<Vec<ParticipantIdentity>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ParticipantIdentity {
    control_index: u32,
    owner_id: String,
    runtime_type: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Control {
    index: u32,
    name: Option<String>,
    kind: Option<String>,
    visible: Option<bool>,
    enabled: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Card {
    control_index: u32,
    spell_id: u32,
    template_id: u32,
    template_name: String,
    spell_type: Option<String>,
    school_id: u32,
    enchantment_id: Option<u32>,
    treasure: Option<bool>,
    checked_candidate: Option<bool>,
    castable_candidate: Option<bool>,
    grayed_candidate: Option<bool>,
    effects: Vec<Effect>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Effect {
    effect_type: u32,
    target: u32,
    school_id: u32,
    parameter: i32,
    rounds: u32,
    parameter_per_round: Option<i32>,
    cloaked: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Participant {
    control_index: Option<u32>,
    owner_id: String,
    template_id: String,
    team_id: i32,
    is_player: bool,
    school_id: u32,
    health: Option<u32>,
    max_health: Option<u32>,
    health_hidden: bool,
    pips: Value,
    school_pips_known: Option<bool>,
}

fn parse(value: &Value) -> Result<Read> {
    parse_with_review(value, None)
}

fn parse_with_review(value: &Value, evidence: Option<&party::Evidence>) -> Result<Read> {
    let mut read: Read = serde_json::from_value(value.clone())?;
    let duel = &mut read.combat_context.duel_candidates;
    duel.round = match duel.observed_round {
        Some(0) => return Err("Recorded duel round is zero".into()),
        Some(number) => Some(number),
        None => match evidence {
            Some(ev) => Some(
                ev.checked_hand_round(read.observed_utc_ticks)?
                    .ok_or("Missing saved hand for round recovery")?,
            ),
            None => None,
        },
    };
    if let Some(evidence) = evidence {
        read.reviewed_party_actor = Some(evidence.actor(&read, value)?);
        // A numbered duel already passed the ordinary visual, card and roster checks.
        // Any attached hand must agree as well, before the coach can see this read.
        if read.duel().observed_round.is_some() {
            evidence.checked_hand_round(read.observed_utc_ticks)?;
        }
    }
    let ctx = &read.combat_context;
    let owners: BTreeSet<_> = ctx
        .field_candidates
        .participants
        .iter()
        .map(|p| p.owner_id.clone())
        .collect();
    let players = ctx
        .field_candidates
        .participants
        .iter()
        .filter(|p| p.is_player)
        .count();
    if !read.cleanup_confirmed
        || !ctx.planning_visible
        || !ctx.hand_visible
        || ctx.duel_candidates.status != "matched"
        || ctx.duel_candidates.phase != "planning"
        || ctx.duel_candidates.id.is_empty()
        || ctx.duel_candidates.id.is_empty()
        || read.observed_utc_ticks == 0
        || owners != ctx.duel_candidates.participant_owner_ids
        || owners.len() != ctx.field_candidates.participants.len()
        || (read.reviewed_party_actor.is_none() && players != 1)
        || ctx.field_candidates.cards.len() > 16
        || ctx
            .field_candidates
            .cards
            .iter()
            .map(|card| card.spell_id)
            .collect::<BTreeSet<_>>()
            .len()
            != ctx.field_candidates.cards.len()
    {
        return Err("Recorded planning context is incomplete or ambiguous".into());
    }
    if let Some(prompt) = &read.selection_prompt {
        read.combat_context.screen_allows_choice = Some(
            prompt.mode == "select-discard"
                && prompt.duel == read.duel().id
                && Some(prompt.round) == read.duel().round
                && prompt.wizard == read.player().owner_id
                && prompt.tree_utc_ticks == read.observed_utc_ticks
                && prompt.frame_utc_ticks > 0
                && prompt.tree_utc_ticks.abs_diff(prompt.frame_utc_ticks) <= 1_500_000,
        );
    }
    Ok(read)
}

impl Read {
    fn duel(&self) -> &Duel {
        &self.combat_context.duel_candidates
    }

    fn numbered_round(&self) -> Result<u32> {
        self.duel()
            .round
            .ok_or_else(|| "Round number required for chronological replay".into())
    }

    fn player(&self) -> &Participant {
        if let Some(index) = self.reviewed_party_actor {
            return &self.combat_context.field_candidates.participants[index];
        }
        self.combat_context
            .field_candidates
            .participants
            .iter()
            .find(|p| p.is_player)
            // INFALLIBLE: parse_read rejects any Read where reviewed_party_actor.is_none() && players != 1.
            .expect("validated planning roster")
    }

    fn state(&self) -> Value {
        json!({
            "duelId": self.duel().id, "round": self.duel().round,
            "observedUtcTicks": self.observed_utc_ticks.to_string(),
            "wizard": self.player().owner_id, "phase": "planning", "source": "saved-client-candidates",
            "participants": self.combat_context.field_candidates.participants.iter().map(|p| json!({
                "subjectId": p.owner_id, "templateId": p.template_id, "team": p.team_id, "schoolId": p.school_id,
                "health": p.visible_health(), "maxHealth": p.max_health.filter(|_| !p.health_hidden),
                "pips": p.pips, "ownSchoolPipCapacity": p.own_school_capacity(), "activeEffects": null
            })).collect::<Vec<_>>(),
            "hand": self.combat_context.field_candidates.cards.iter().map(|c| json!({
                "instanceId": c.spell_id, "templateId": c.template_id, "name": c.template_name,
                "castabilityObserved": c.castable_candidate, "numericPipCost": null
            })).collect::<Vec<_>>(),
            "encounterCheats": null,
        })
    }
}

impl Context {
    fn hand_unselected(&self) -> bool {
        self.field_candidates.selected_card.is_none()
            && !self.field_candidates.cards.is_empty()
            && self.screen_allows_choice != Some(false)
            && self.field_candidates.cards.iter().all(|card| {
                card.checked_candidate == Some(false)
                    || (card.checked_candidate.is_none() && self.screen_allows_choice == Some(true))
            })
    }

    // A missing round cannot relax the requirement to identify the entire displayed hand.
    fn complete_hand(&self) -> bool {
        let fields = &self.field_candidates;
        if fields.cards.is_empty() || fields.rejected.as_ref().is_none_or(|rows| !rows.is_empty()) {
            return false;
        }
        let mut displayed = BTreeSet::new();
        for control in &self.controls {
            let card_control = control.kind.as_deref() == Some("hand-descendant")
                && control
                    .name
                    .as_deref()
                    .and_then(|name| name.strip_prefix("Card"))
                    .is_some_and(|number| {
                        !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
                    });
            if card_control
                && control.visible != Some(false)
                && (control.visible.is_none() || !displayed.insert(control.index))
            {
                return false;
            }
        }
        let decoded: BTreeSet<_> = fields.cards.iter().map(|card| card.control_index).collect();
        decoded.len() == fields.cards.len()
            && decoded == displayed
            && fields
                .cards
                .iter()
                .all(|card| card.spell_id > 0 && card.template_id > 0)
    }
}

fn school(id: u32) -> Option<MagicSchool> {
    match id {
        2343174 => Some(MagicSchool::Fire),
        72777 => Some(MagicSchool::Ice),
        83375795 => Some(MagicSchool::Storm),
        2448141 => Some(MagicSchool::Myth),
        2330892 => Some(MagicSchool::Life),
        78318724 => Some(MagicSchool::Death),
        1429009101 => Some(MagicSchool::Shadow),
        1027491821 => Some(MagicSchool::Balance),
        _ => None,
    }
}

impl Participant {
    /// Capacity for an ordinary spell of the participant's own school. This
    /// describes available pips, not the cost or damage of an enemy's next cast.
    fn own_school_capacity(&self) -> Option<u32> {
        if self.school_pips_known != Some(true) {
            return None;
        }
        let school = school(self.school_id)?;
        school.school_pip_index()?;
        // The live observer preserves dictionary keys ("power"). Older replays
        // capitalized them with the surrounding schema ("Power").
        let values = self.pips.as_object()?;
        let count = |name: &str| {
            let mut matches = values
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case(name));
            let (_, value) = matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            u8::try_from(value.as_u64()?).ok()
        };
        let mut pool = CombatPips::new(count("Generic")?.into(), count("Power")?.into(), 0);
        for (index, name) in ["Fire", "Ice", "Storm", "Myth", "Life", "Death", "Balance"]
            .iter()
            .enumerate()
        {
            pool.school_pips[index] = count(name)?;
        }
        if pool.regular_pips + pool.power_pips + pool.total_school_pips() > 7 {
            return None;
        }
        Some(pool.effective_pips(school, school))
    }

    fn visible_health(&self) -> Option<u32> {
        self.health.filter(|_| !self.health_hidden)
    }

    fn base_model(&self, seat: usize) -> Option<CombatantState> {
        let (health, max) = (self.visible_health()?, self.max_health?);
        if health > max || max == 0 {
            return None;
        }
        let mut model = CombatantState::new(
            seat,
            self.owner_id.clone(),
            school(self.school_id)?,
            f64::from(health),
        );
        model.max_health = f64::from(max);
        if let Some(capacity) = self.own_school_capacity() {
            model.enemy_effective_pips = capacity;
        }
        Some(model)
    }
}

impl Card {
    fn direct_friendly_heal(&self) -> Option<&Effect> {
        let [effect] = self.effects.as_slice() else {
            return None;
        };
        (effect.effect_type == 3
            && effect.target == 9
            && effect.school_id == self.school_id
            && effect.rounds == 0
            && effect.parameter > 0)
            .then_some(effect)
    }

    fn model(&self, slot: usize, player_school_id: u32) -> Option<CombatCardCandidate> {
        let spell_school = school(self.school_id)?;
        // The control confirms current eligibility without measuring any of the pip costs.
        let model = |kind| {
            CombatCardCandidate::from_unpriced_observation(
                slot,
                self.template_name.clone(),
                spell_school,
                kind,
            )
        };
        let effects = self.effects.as_slice();
        // The recorded Furnace's +10 Ice vulnerability binds 23 to
        // kModifyIncomingDamage. Restrict ward advice to one visible universal
        // reduction, since the opponent's next attack school is unknown.
        if self.spell_type.as_deref() == Some("Ward") {
            if let [effect] = effects {
                if effect.effect_type == 23
                    && effect.school_id == 80289
                    && matches!(effect.target, 9 | 11)
                    && (-100..0).contains(&effect.parameter)
                    && effect.rounds == 0
                    && effect.parameter_per_round == Some(0)
                    && effect.cloaked == Some(false)
                {
                    return Some(
                        model(SpellCardType::ShieldSelf)
                            .with_buff(f64::from(-effect.parameter) / 100.0),
                    );
                }
            }
            return None;
        }
        if let Some(heal) = self.direct_friendly_heal() {
            return Some(model(SpellCardType::HealSelf).with_heal(f64::from(heal.parameter)));
        }
        if effects
            .iter()
            .any(|e| matches!(e.effect_type, 1 | 3 | 76 | 77))
        {
            let mut attack = None;
            let mut card = model(SpellCardType::HealSelf);
            for e in effects {
                let total = u32::try_from(e.parameter).ok().filter(|x| *x > 0)?;
                if e.parameter_per_round.unwrap_or(0) != 0 {
                    return None;
                }
                match (e.effect_type, e.target, e.rounds) {
                    (1 | 76, target @ (5 | 8), rounds)
                        if e.school_id == self.school_id
                            && attack.is_none_or(|previous| previous == target) =>
                    {
                        attack = Some(target);
                        if e.effect_type == 1 && rounds == 0 && card.base_damage == 0.0 {
                            card.base_damage = f64::from(total);
                        } else if e.effect_type == 76
                            && rounds > 0
                            && card.periodic_damage.is_none()
                        {
                            card.periodic_damage = Some(PeriodicEffect { total, rounds });
                        } else {
                            return None;
                        }
                    }
                    (3, 9 | 11, 0)
                        if (e.target == 11 || effects.len() == 1) && card.heal_amount == 0.0 =>
                    {
                        card.heal_amount = f64::from(total);
                    }
                    (77, 11, rounds) if rounds > 0 && card.periodic_self_heal.is_none() => {
                        card.periodic_self_heal = Some(PeriodicEffect { total, rounds });
                    }
                    _ => return None,
                }
            }
            card.card_type = match attack {
                Some(5) => SpellCardType::DamageAoE,
                Some(8) if card.periodic_damage.is_some() => SpellCardType::DamageOverTime,
                Some(8) => SpellCardType::DamageSingle,
                _ => SpellCardType::HealSelf,
            };
            return Some(card);
        }
        if !effects.is_empty()
            && effects
                .iter()
                .all(|e| e.effect_type == 28 && e.target == 9 && e.rounds == 0 && e.parameter > 0)
        {
            let buff = effects.iter().find(|e| e.school_id == player_school_id)?;
            return Some(
                model(SpellCardType::BladeSelf).with_buff(f64::from(buff.parameter) / 100.0),
            );
        }
        None
    }
}

fn forecast(read: &Read) -> Value {
    forecast_with_profile(read, None)
}

fn forecast_with_profile(read: &Read, profile: Option<(&CombatProfile, ProfileMode)>) -> Value {
    forecast_with_survival(read, profile, None)
}

fn forecast_with_survival(
    read: &Read,
    profile: Option<(&CombatProfile, ProfileMode)>,
    samples: Option<&[scenarios::Sample]>,
) -> Value {
    let ctx = &read.combat_context;
    let hand_issue = if !ctx.hand_unselected() {
        Some("hand-selection-unconfirmed")
    } else if read.duel().round.is_none() && !ctx.complete_hand() {
        Some("planning-hand-incomplete")
    } else {
        None
    };
    let mut receipt = match hand_issue {
        Some(reason) => json!({"support": "waiting", "reason": reason, "proposal": null}),
        None => choose(read, profile, samples),
    };
    if let Some((_, mode)) = profile {
        receipt["profileMode"] = json!(mode);
    }
    receipt["basis"] = json!({
        "duelId": read.duel().id, "wizard": read.player().owner_id, "round": read.duel().round,
        "observedUtcTicks": read.observed_utc_ticks.to_string()
    });
    receipt["dispatchAuthorized"] = json!(false);
    receipt["healPipReserve"] =
        json!("unknown: numeric card costs and the post-cast pip pool are unverified");
    if hand_issue.is_some() {
        receipt["candidates"] = json!([]);
        return receipt;
    }
    receipt["preparation"] = json!({
        "source": "recorded-planning-hand",
        "participants": read.combat_context.field_candidates.participants.iter().map(|p| json!({
            "subjectId": p.owner_id, "teamId": p.team_id, "schoolId": p.school_id,
            "health": p.visible_health(), "maxHealth": p.max_health.filter(|_| !p.health_hidden),
            "ownSchoolPipCapacity": p.own_school_capacity()
        })).collect::<Vec<_>>(),
        "damageEnchantmentPlan": receipt.as_object_mut().and_then(|r| r.remove("damageEnchantmentPlan")),
        "incomingDamageBeforeNextAction": null
    });
    receipt["candidates"] = json!(read
        .combat_context
        .field_candidates
        .cards
        .iter()
        .enumerate()
        .map(|(slot, card)| candidate_receipt(read, slot, card))
        .collect::<Vec<_>>());
    receipt
}

fn observed_control(ctx: &Context, card: &Card) -> bool {
    let mut matching = ctx
        .controls
        .iter()
        .filter(|c| c.index == card.control_index);
    matches!(matching.next(), Some(c) if c.visible == Some(true) && c.enabled == Some(true))
        && matching.next().is_none()
        && ctx
            .field_candidates
            .cards
            .iter()
            .filter(|c| c.control_index == card.control_index)
            .count()
            == 1
        && card.spell_id != 0
        && ctx.hand_unselected()
        && card.castable_candidate == Some(true)
        && card.grayed_candidate == Some(false)
}

/// Each branch describes the immediate base effect *if* the cast resolves. Later
/// enemy actions, mitigation, chance outcomes and pip spend remain unobserved.
fn candidate_receipt(read: &Read, slot: usize, card: &Card) -> Value {
    let actor = read.player();
    let ctx = &read.combat_context;
    let mut entry = json!({
        "instanceId": card.spell_id, "templateId": card.template_id, "name": card.template_name,
        "castableObserved": card.castable_candidate, "pipCost": null,
        "pipPoolAfter": null, "healthAtNextHand": null, "enemyResponse": null,
        "baseEffectsOnResolution": null
    });
    if !observed_control(ctx, card) {
        entry["status"] = json!("control-or-castability-unconfirmed");
        return entry;
    }
    let Some(model) = card.model(slot, actor.school_id) else {
        if let [e] = card.effects.as_slice() {
            if e.effect_type == 52 && e.target == 1 && e.parameter > 0 && e.rounds == 0 {
                entry["status"] = json!("enchantment-requires-compatible-card");
                entry["enchantment"] = json!({"targetMode":"spell","baseDamageBonus":e.parameter});
                return entry;
            }
        }
        entry["status"] = json!("effects-unmodeled");
        return entry;
    };
    entry["status"] = json!("conditional-base-effects");
    if read.reviewed_party_actor.is_some() && card.direct_friendly_heal().is_some() {
        entry["friendlyHealOptions"] = party::friendly_heal_options(read, model.heal_amount as u32);
    }
    let effects = match model.card_type {
        SpellCardType::DamageSingle | SpellCardType::DamageOverTime | SpellCardType::DamageAoE => {
            let impact = model.base_damage as u32;
            let targets = ctx
                .field_candidates
                .participants
                .iter()
                .filter(|p| p.team_id != actor.team_id)
                .filter_map(|p| {
                    p.visible_health().filter(|&hp| hp > 0).map(|hp| {
                        json!({
                            "subjectId": p.owner_id,
                            "baseImmediateHpLoss": impact.min(hp),
                            "baseHealthAfterHit": hp.saturating_sub(impact)
                        })
                    })
                })
                .collect::<Vec<_>>();
            let delayed = model.periodic_damage.as_ref().map(|e|json!({"baseTotalPerTarget": e.total, "rounds": e.rounds, "observedTicks": null}));
            json!({"targetMode": if model.card_type == SpellCardType::DamageAoE {"all-enemies"} else {"one-enemy"},
                "targets": targets, "delayedDamage": delayed})
        }
        SpellCardType::BladeSelf => json!({"targetMode":"self","subjectId":actor.owner_id,
            "baseBladePercentForCasterSchool":(model.buff_percentage*100.0).round() as i32,
            "retainedAtNextHand":null}),
        SpellCardType::ShieldSelf => json!({"targetMode":"self","subjectId":actor.owner_id,
            "universalWardPercent": -card.effects[0].parameter,
            "eligibleIncomingHit":null, "preventedDamage":null, "retainedAtNextHand":null}),
        SpellCardType::HealSelf => json!({"targetMode":"self","subjectId":actor.owner_id,
            "baseHeal": model.heal_amount as u32, "baseHealthAfterHeal":actor.visible_health().zip(actor.max_health)
                .filter(|(hp,max)|hp<=max).map(|(hp,max)|hp.saturating_add(model.heal_amount as u32).min(max))}),
        _ => Value::Null,
    };
    entry["baseEffectsOnResolution"] = effects;
    if model.heal_amount > 0.0 || model.periodic_self_heal.is_some() {
        entry["casterHealing"] = json!({"subjectId":actor.owner_id,"baseImmediate":model.heal_amount as u32,
            "overTime":model.periodic_self_heal,"observedTicks":null});
    }
    entry
}

/// Compare each one-enchant branch against the best immediately available play.
fn damage_enchantment_plan(
    read: &Read,
    evaluator: &CombatTurnEvaluator,
    view: &CombatCoachView<'_>,
) -> Option<Value> {
    use maelstrom_w101::combat_turn_evaluator::CombatDecision;
    let ctx = &read.combat_context;
    let cards = &ctx.field_candidates.cards;
    let foes: Vec<_> = view.enemies.iter().map(|foe| foe.model.clone()).collect();
    let mut hand: Vec<_> = view.hand.iter().map(|card| card.model.clone()).collect();
    let options = |hand: &[CombatCardCandidate]| {
        evaluator.evaluate_observed_options(hand, &view.player.model, &foes)
    };
    let mut best_option = options(&hand).into_iter().next()?;
    let mut choices = Vec::new();
    let mut best = None;
    for modifier in cards.iter().filter(|card| observed_control(ctx, card)) {
        let [effect] = modifier.effects.as_slice() else {
            continue;
        };
        if (
            effect.effect_type,
            effect.target,
            effect.rounds,
            effect.school_id,
        ) != (52, 1, 0, 80289)
            || effect.parameter_per_round.unwrap_or(0) != 0
        {
            continue;
        }
        let Ok(bonus) = u32::try_from(effect.parameter) else {
            continue;
        };
        if cards
            .iter()
            .filter(|c| c.spell_id == modifier.spell_id)
            .count()
            != 1
        {
            continue;
        }
        for index in 0..hand.len() {
            let original = &hand[index];
            let slot = original.slot_index;
            let card = &cards[slot];
            if cards.iter().filter(|c| c.spell_id == card.spell_id).count() != 1
                || card.treasure != Some(false)
                || card.enchantment_id != Some(0)
                || card.template_name.starts_with("Wand-")
            {
                continue;
            }
            let Some(projected) = original.with_flat_damage_enchant(bonus) else {
                continue;
            };
            let branch = json!({
                "modifierInstance": modifier.spell_id, "targetInstance": card.spell_id,
                "targetName": card.template_name, "modifierTemplate": modifier.template_id,
                "targetTemplate": card.template_id, "hitBefore": original.base_damage,
                "hitAfter": projected.base_damage, "dotBefore": original.periodic_damage,
                "dotAfter": projected.periodic_damage, "selfHeal": projected.heal_amount,
                "selfHot": projected.periodic_self_heal, "basis": "projection-from-recorded-damage-split"
            });
            let saved = std::mem::replace(&mut hand[index], projected);
            let ranked = options(&hand);
            hand[index] = saved;
            let Some(option) = ranked.iter().find(|option| {
                matches!(option.decision,
                CombatDecision::PlayCard { slot_index, .. } if slot_index == slot)
            }) else {
                continue;
            };
            if option.compare_rank(&best_option).is_gt() {
                best_option = option.clone();
                best = Some(branch.clone());
            }
            choices.push(branch);
        }
    }
    if choices.is_empty() {
        return None;
    }
    Some(json!({"branches": choices, "recommendedPair": best,
        "nextStep": if best.is_some() { "enchant-then-reobserve" } else { "keep-base-play" },
        "requiresObservedReplacementBeforeCast": true, "dispatchAuthorized": false}))
}

fn choose(
    read: &Read,
    profile: Option<(&CombatProfile, ProfileMode)>,
    samples: Option<&[scenarios::Sample]>,
) -> Value {
    let ctx = &read.combat_context;
    let fields = &ctx.field_candidates;
    let wait = |reason| json!({"support": "waiting", "reason": reason, "proposal": null});
    let Some(player) = read.player().base_model(4) else {
        return wait("player-state-unmodeled");
    };
    let player = CombatCoachParticipant {
        subject_id: read.player().owner_id.clone(),
        model: player,
    };
    let mut foes: Vec<_> = fields
        .participants
        .iter()
        .filter(|p| p.team_id != read.player().team_id)
        .collect();
    if read.reviewed_party_actor.is_some() {
        foes.sort_by(|a, b| a.owner_id.cmp(&b.owner_id));
    }
    let Some(enemies) = foes
        .iter()
        .enumerate()
        .map(|(i, p)| {
            Some(CombatCoachParticipant {
                subject_id: p.owner_id.clone(),
                model: p.base_model(i)?,
            })
        })
        .collect::<Option<Vec<_>>>()
    else {
        return wait("opponent-state-unmodeled");
    };
    if read.reviewed_party_actor.is_none() && foes.len() + 1 != fields.participants.len() {
        return wait("solo-policy-only");
    }
    if foes.is_empty() || foes.len() > 4 || !player.model.is_alive {
        return wait("roster-unmodeled");
    }
    let hand: Vec<_> = fields
        .cards
        .iter()
        .enumerate()
        .filter_map(|(slot, c)| {
            if !observed_control(ctx, c) {
                return None;
            }
            Some(CombatCoachCard {
                subject_id: format!("spell:{}", c.spell_id),
                enabled: true,
                model: c.model(slot, read.player().school_id)?,
            })
        })
        .collect();
    let context = CombatCoachContext {
        snapshot_id: format!("{}-{}", read.duel().id, read.observed_utc_ticks),
        encounter_id: read.duel().id.clone(),
        wizard_id: player.subject_id.clone(),
        round: read.duel().round,
        observed_ms: read.observed_utc_ticks / 10_000,
    };
    let view = CombatCoachView {
        context: &context,
        planning: ctx.planning_visible && ctx.hand_visible,
        card_selected: !ctx.hand_unselected(),
        player: &player,
        enemies: &enemies,
        hand: &hand,
    };
    let evaluator = CombatTurnEvaluator::new(player.model.school, 0.0);
    let evaluator = match profile {
        Some((p, mode)) => match p.for_observed_hand(
            &evaluator,
            &context.wizard_id,
            &hand,
            read.gear_id.as_deref(),
            mode,
        ) {
            Ok(evaluator) => evaluator,
            Err(reason) => return wait(reason),
        },
        None => evaluator,
    };
    let advice = if read.reviewed_party_actor.is_some()
        && party::has_control_identity(read, read.player())
    {
        let mut allies: Vec<_> = fields
            .participants
            .iter()
            .filter(|p| {
                p.is_player
                    && p.team_id == read.player().team_id
                    && p.owner_id != player.subject_id
                    && party::has_control_identity(read, p)
            })
            .collect();
        // These seats are replay-local ordering keys. Only owner IDs leave the coach.
        allies.sort_by(|a, b| a.owner_id.cmp(&b.owner_id));
        let allies: Vec<_> = allies
            .into_iter()
            .enumerate()
            .filter_map(|(i, ally)| {
                Some(CombatCoachParticipant {
                    subject_id: ally.owner_id.clone(),
                    model: ally.base_model(5 + i)?,
                })
            })
            .collect();
        let slots: Vec<_> = hand
            .iter()
            .filter(|c| {
                fields.cards[c.model.slot_index]
                    .direct_friendly_heal()
                    .is_some()
            })
            .map(|c| c.model.slot_index)
            .collect();
        suggest_observed_party_card(&evaluator, &view, context.observed_ms, &allies, &slots)
    } else {
        suggest_observed_card(&evaluator, &view, context.observed_ms)
    };
    let Some(advice) = advice else {
        return wait("no-supported-observed-castable-play");
    };
    let baseline = advice;
    let eligible_hand;
    let mut survival = Value::Null;
    let view = if let Some(samples) = samples {
        let (slots, mut evidence) = match scenarios::survival_candidates(read, &hand, samples) {
            Ok(decision) => decision,
            Err(error) => return wait(&error.to_string()),
        };
        evidence["baselineCard"] = json!(baseline.card_subject_id);
        survival = evidence;
        eligible_hand = hand
            .iter()
            .filter(|c| slots.contains(&c.model.slot_index))
            .cloned()
            .collect::<Vec<_>>();
        CombatCoachView {
            hand: &eligible_hand,
            ..view
        }
    } else {
        view
    };
    let advice = if samples.is_some() {
        if let Some(advice) = suggest_observed_card(&evaluator, &view, context.observed_ms) {
            advice
        } else if view.hand.len() == 1 && view.hand[0].model.card_type == SpellCardType::HealSelf {
            maelstrom_w101::combat_coach::CombatCoachSuggestion {
                actor_subject_id: player.subject_id.clone(),
                card_subject_id: view.hand[0].subject_id.clone(),
                spell_name: view.hand[0].model.name.clone(),
                target: CombatCoachTarget::Caster(player.subject_id.clone()),
                estimated_damage: 0.0,
                modeled_finisher: false,
                context: context.clone(),
                rationale: String::from(
                    "Selected lifesaving self-heal from independent survival history",
                ),
            }
        } else {
            return wait("no-supported-survival-play");
        }
    } else {
        baseline
    };
    let Some(chosen) = hand.iter().find(|c| c.subject_id == advice.card_subject_id) else {
        return wait("coach-card-not-in-hand");
    };
    let target = match &advice.target {
        CombatCoachTarget::AllEnemies => {
            json!({"kind":"all-enemies", "subjects": enemies.iter()
            .filter(|foe| foe.model.is_alive).map(|foe| &foe.subject_id).collect::<Vec<_>>() })
        }
        CombatCoachTarget::Caster(id) => json!({"kind":"self", "subject":id}),
        CombatCoachTarget::Ally(id) => json!({"kind":"ally", "subject":id}),
        CombatCoachTarget::Enemy(id) => json!({"kind":"enemy", "subject":id}),
    };
    json!({
        "support": if read.reviewed_party_actor.is_some() { "party-replay-advisory" } else { "base-model-advisory" },
        "castability": "recorded-candidate",
        "coach": {"context": advice.context, "rationale": advice.rationale, "actorSubjectId": advice.actor_subject_id,
            "cardSubjectId": advice.card_subject_id},
        "survival":survival,
        "damageEnchantmentPlan": damage_enchantment_plan(read, &evaluator, &view),
        "estimatedDamage": advice.estimated_damage,
        "unknownModifiers": ["wards", "charms", "resistance", "critical", "gear", "cheats", "numericPipCost"],
        "proposal": {"instanceId": fields.cards[chosen.model.slot_index].spell_id, "name": advice.spell_name, "target": target}
    })
}

fn project(bundle: &Value) -> Result<Value> {
    let cast = &bundle["cast"];
    let turn = &bundle["turn"];
    let before = parse(&bundle["before"])?;
    let after = parse(&bundle["after"])?;
    let before_round = before.numbered_round()?;
    let after_round = after.numbered_round()?;
    let later = (!bundle["later"].is_null())
        .then(|| parse(&bundle["later"]))
        .transpose()?;
    let opening = bundle["openings"]
        .as_array()
        .ok_or("Missing opening hands")?;
    let same_duel = |read: &Read| {
        read.target == before.target
            && read.duel().id == before.duel().id
            && read.player().owner_id == before.player().owner_id
    };
    if cast["schemaVersion"] != 1
        || cast["duelId"] != before.duel().id
        || cast["round"] != before_round
        || cast["clientBuild"] != before.target["ImageSha256"]
        || opening.is_empty()
        || opening.len() > 16
        || !same_duel(&after)
        || before_round.checked_add(1) != Some(after_round)
        || before.observed_utc_ticks >= after.observed_utc_ticks
        || later.as_ref().is_some_and(|read| {
            !same_duel(read)
                || read.duel().round.is_none()
                || after_round.checked_add(1) != read.duel().round
                || after.observed_utc_ticks >= read.observed_utc_ticks
        })
    {
        return Err("Round evidence belongs to a different context".into());
    }
    let (released_selection, damage_over_time) = reconcile_cast(cast, turn, &before, &after)?;
    let mut duels = BTreeSet::new();
    let openings: Vec<_> = opening.iter().map(|entry| -> Result<Value> {
        let read = parse(&entry["read"])?;
        if read.numbered_round()? != 1 || read.duel().id != entry["duelId"]
            || read.target["ImageSha256"] != before.target["ImageSha256"]
            || read.player().owner_id != before.player().owner_id
            || !duels.insert(read.duel().id.clone())
        {
            return Err("Opening does not match a distinct round-one encounter".into());
        }
        Ok(json!({"present": read.state(), "future": forecast(&read), "evidence": entry["evidence"]}))
    }).collect::<Result<_>>()?;
    Ok(json!({
        "schemaVersion": 1, "mode": "offline-replay", "liveQualified": false, "dispatches": 0,
        "past": {
            "round": before.duel().round, "cast": cast["maelstromCast"], "releasedSelection": released_selection,
            "beforeUtcTicks": before.observed_utc_ticks.to_string(), "afterUtcTicks": after.observed_utc_ticks.to_string(),
            "enemyAnimation": cast["enemyAnimation"], "duelLogMatched": cast["duelLogMatched"]
        },
        "present": after.state(),
        "future": {"nextPlay": forecast(&after), "damageOverTime": damage_over_time},
        "holdout": later.as_ref().map(|read| json!({"observation": read.state(), "effectAttribution": null})),
        "openingHands": openings, "sources": bundle["sources"],
        "roundComparison": compare_round(cast, turn, &before, &after, &bundle["openingSnapshot"])?,
    }))
}

fn compare_round(
    cast: &Value,
    turn: &Value,
    before: &Read,
    after: &Read,
    snapshot: &Value,
) -> Result<Value> {
    let actor = &before.player().owner_id;
    let initial = RoundState {
        round: before.numbered_round()?,
        combatants: before
            .combat_context
            .field_candidates
            .participants
            .iter()
            .map(|p| Combatant {
                id: p.owner_id.clone(),
                health: p.visible_health(),
            })
            .collect(),
        // Effects already active at capture time are unknown.
        scheduled: Vec::new(),
    };
    let resolve = |action| {
        resolve_round(&initial, actor, action, RoundRemainder::Unknown)
            .map_err(|failure| format!("Round evidence cannot be applied: {failure:?}"))
    };
    let pass = if observed_pass(turn, before, snapshot) {
        json!({"action": "pass", "playerPipSpend": 0, "result": resolve(PlayerAction::Pass)?})
    } else {
        json!({"action": "pass", "status": "unverified-control", "result": null})
    };

    let fact = &cast["maelstromCast"];
    let mut recorded = Value::Null;
    let mut base_cast = Value::Null;
    if let Some(instance) = fact["spell"]["instanceId"].as_u64() {
        let card = before
            .combat_context
            .field_candidates
            .cards
            .iter()
            .find(|card| u64::from(card.spell_id) == instance)
            .ok_or("Missing cast card")?;
        let targets = fact["targets"].as_array().ok_or("Missing cast targets")?;
        let mut observed = Vec::new();
        let mut seen = BTreeSet::new();
        for target in targets {
            let id = target["subjectId"]
                .as_str()
                .ok_or("Missing cast target identity")?;
            if !seen.insert(id) {
                return Err("Duplicate cast target".into());
            }
            let amount =
                u32::try_from(target["damage"].as_u64().ok_or("Missing observed damage")?)?;
            observed.push(RoundEffect::Damage { target: id, amount });
        }
        recorded = json!({"action": &fact["spell"], "basis": "corroborated-health-deltas",
            "result": resolve(PlayerAction::Effects(&observed))?, "nextRoundObserved": after.duel().round});

        if let (Some(model), Some(player_school)) = (
            card.model(0, before.player().school_id),
            school(before.player().school_id),
        ) {
            if matches!(
                model.card_type,
                SpellCardType::DamageSingle | SpellCardType::DamageAoE
            ) {
                let evaluator = CombatTurnEvaluator::new(player_school, 0.0);
                let mut effects = Vec::new();
                let mut comparisons = Vec::new();
                for target in seen {
                    let subject = before
                        .combat_context
                        .field_candidates
                        .participants
                        .iter()
                        .find(|p| p.owner_id == target)
                        .and_then(|p| p.base_model(0))
                        .ok_or("Missing modeled opponent")?;
                    let amount = evaluator.estimate_damage(&model, &[], &subject) as u32;
                    let hp_before = subject.current_health as u32;
                    let hp_after = after
                        .combat_context
                        .field_candidates
                        .participants
                        .iter()
                        .find(|p| p.owner_id == target)
                        .and_then(Participant::visible_health)
                        .ok_or("Missing next health for scored target")?;
                    let observed_loss = hp_before
                        .checked_sub(hp_after)
                        .ok_or("Invalid observed loss")?;
                    let base_loss = amount.min(hp_before);
                    comparisons.push(json!({"subjectId":target,"predictedBaseImmediateHpLoss":base_loss,
                        "observedIntervalHpLoss":observed_loss,"observedMinusBase":i64::from(observed_loss)-i64::from(base_loss)}));
                    effects.push(RoundEffect::Damage { target, amount });
                    if let [_, delayed] = card.effects.as_slice() {
                        if delayed.effect_type == 76 && delayed.parameter > 0 {
                            effects.push(RoundEffect::Schedule(ScheduledDamage {
                                id: format!("{instance}:{target}"),
                                target: target.to_owned(),
                                total_remaining: u32::try_from(delayed.parameter)?,
                                ticks_remaining: u16::try_from(delayed.rounds)?,
                            }));
                        }
                    }
                }
                base_cast = json!({"action": &fact["spell"], "basis": "base-effects-only",
                    "predictionComparison":{"basis":"retrospective-base-hit-vs-round-interval",
                        "targets":comparisons,"differenceAttribution":null},
                    "result": resolve(PlayerAction::Effects(&effects))?});
            }
        }
    }
    Ok(json!({
        "initial": initial, "recordedCast": recorded, "baseCast": base_cast, "pass": pass,
        "unknownBefore": ["active-effects", "turn-order"],
        "unresolvedRemainder": ["enemy-action", "effect-tick-order-and-amounts", "next-hand", "next-pip-pool"],
        "counterfactualNextRound": null,
    }))
}

fn observed_pass(turn: &Value, before: &Read, snapshot: &Value) -> bool {
    snapshot["Id"]
        .as_str()
        .is_some_and(|id| turn["openingSnapshotId"] == id)
        && snapshot["Target"] == before.target
        && snapshot["EncounterId"] == before.duel().id
        && snapshot["PlayerSubjectId"] == before.player().owner_id
        && before
            .duel()
            .round
            .is_some_and(|round| snapshot["Round"] == round)
        && snapshot["Phase"] == 2
        && snapshot["CleanupConfirmed"] == true
        && snapshot["SelectedCardSubjectId"].is_null()
        && snapshot["Controls"].as_array().is_some_and(|controls| {
            controls
                .iter()
                .filter(|control| control["Role"] == 3 && control["Enabled"] == true)
                .count()
                == 1
        })
}

fn reconcile_cast(
    cast: &Value,
    turn: &Value,
    before: &Read,
    after: &Read,
) -> Result<(Value, Value)> {
    if turn["target"] != before.target {
        return Err("Turn receipt refers to a different target".into());
    }
    let fact = &cast["maelstromCast"];
    if fact.is_null() {
        return Ok((Value::Null, Value::Null));
    }
    let card_id = fact["spell"]["instanceId"]
        .as_u64()
        .ok_or("Missing cast instance")?;
    let archived_card = before
        .combat_context
        .field_candidates
        .cards
        .iter()
        .find(|card| {
            u64::from(card.spell_id) == card_id
                && fact["spell"]["templateId"] == card.template_id
                && fact["spell"]["name"] == card.template_name
        })
        .ok_or("Cast card missing from the archived hand")?;
    let subject = format!("spell:{card_id}");
    let events = turn["events"].as_array().ok_or("Missing turn events")?;
    let release = events
        .iter()
        .find(|e| {
            e["kind"] == "input-receipt"
                && e["receipt"]["Accepted"] == true
                && e["receipt"]["InputReleased"] == true
                && e["action"]["Control"]["SubjectId"] == subject
        })
        .ok_or("Missing matching released selection")?;
    if turn["plan"]["ControlSubjectId"] != subject
        || fact["actor"]["subjectId"] != before.player().owner_id
        || fact["runtimeActionVerified"] != turn["actionVerified"]
        || cast["enemyAnimation"]["playerHealthBeforeRound"].as_u64()
            != before.player().visible_health().map(u64::from)
        || cast["enemyAnimation"]["playerHealthAfterRound"].as_u64()
            != after.player().visible_health().map(u64::from)
    {
        return Err("Cast or player health disagrees with paired observations".into());
    }
    let targets = fact["targets"].as_array().ok_or("Missing cast targets")?;
    if targets.is_empty()
        || targets.iter().any(|target| {
            let health_at = |read: &Read| {
                read.combat_context
                    .field_candidates
                    .participants
                    .iter()
                    .find(|p| {
                        target["subjectId"] == p.owner_id && p.team_id != read.player().team_id
                    })
                    .and_then(Participant::visible_health)
            };
            match (health_at(before), health_at(after)) {
                (Some(a), Some(b)) if a >= b => {
                    target["healthBefore"] != a
                        || target["healthAfter"] != b
                        || target["damage"] != a - b
                }
                _ => true,
            }
        })
    {
        return Err("Cast target health disagrees with paired observations".into());
    }
    let damage_over_time: Vec<_> = archived_card.effects.iter().filter(|effect| effect.effect_type == 76 && effect.rounds > 0)
        .map(|effect| json!({"baseTotal": effect.parameter, "durationRounds": effect.rounds, "schoolId": effect.school_id,
            "status": "expected-from-template", "observedTicks": null})).collect();
    Ok((release["receipt"].clone(), json!(damage_over_time)))
}

fn build_frame_from_read(
    read: &Read,
    session_id: &str,
    revision: u64,
    gap_ms: u64,
    asset_id: &str,
    scorer_truth: Option<maelstrom_core::recording_env::ScorerTruthLabel>,
) -> Result<maelstrom_core::recording_env::RecordedFrameRecord> {
    use maelstrom_core::recording_env::{
        ClockAlignment, FieldProvenance, LegalActionCandidate, NeutralEntityState,
        NeutralRecordedObservation, ObservationBinding, PartyVitalEntry, RecordedFrameRecord,
        ReplayModalityMask, ReplayNamespace, UiTreeNodeRef,
    };
    use std::collections::BTreeMap;

    let duel_id = read.combat_context.duel_candidates.id.trim();
    if duel_id.is_empty() {
        return Err("duel_id is empty".into());
    }
    let ns = ReplayNamespace::new(session_id).map_err(|e| format!("{e:?}"))?;
    let virtual_time_ms = read.observed_utc_ticks / 10_000;
    let clock = ClockAlignment {
        source_clock_ms: virtual_time_ms,
        virtual_time_ms,
        uncertainty_ms: 0,
        gap_ms,
    };

    let actor_id = read
        .combat_context
        .field_candidates
        .participants
        .iter()
        .find(|p| p.is_player)
        .map(|p| p.owner_id.clone())
        .unwrap_or_else(|| "unknown-player".to_string());

    let binding = ObservationBinding {
        target_session_id: session_id.to_string(),
        target_window_id: read
            .target
            .get("WindowHandle")
            .and_then(|v| v.as_u64())
            .map(|h| format!("hwnd-{h}"))
            .unwrap_or_else(|| "w101-recorded-window".to_string()),
        encounter_id: duel_id.to_string(),
        actor_id: actor_id.clone(),
        round: read.combat_context.duel_candidates.round,
        revision,
        card_instance_id: None,
    };

    let mut entities = Vec::new();
    let mut party_vitals = Vec::new();
    for p in &read.combat_context.field_candidates.participants {
        let prov = if p.health_hidden || p.health.is_none() || p.max_health.is_none() {
            FieldProvenance::missing("w101-combat-log")
        } else {
            FieldProvenance::observed("w101-combat-log", 0, 1.0)
        };
        let ratio = match (p.health, p.max_health) {
            (Some(hp), Some(max_hp)) if !p.health_hidden && max_hp > 0 => {
                Some((hp as f64 / max_hp as f64).clamp(0.0, 1.0))
            }
            _ => None,
        };
        entities.push(NeutralEntityState {
            entity_id: p.owner_id.clone(),
            role: if p.is_player {
                "player".to_string()
            } else {
                format!("team-{}", p.team_id)
            },
            label: p.template_id.clone(),
            health_ratio: ratio,
            provenance: prov.clone(),
        });
        if p.is_player {
            party_vitals.push(PartyVitalEntry {
                actor_id: p.owner_id.clone(),
                is_self: p.owner_id == actor_id,
                hp: p.health.unwrap_or(0),
                max_hp: p.max_health.unwrap_or(0),
                incoming_pressure: 0.0,
                provenance: prov,
            });
        }
    }

    let mut legal_action_candidates = Vec::new();
    for c in &read.combat_context.field_candidates.cards {
        let legal = c.castable_candidate.unwrap_or(false) && !c.grayed_candidate.unwrap_or(false);
        legal_action_candidates.push(LegalActionCandidate {
            action_id: format!("spell:{}:ctrl:{}", c.spell_id, c.control_index),
            label: c.template_name.clone(),
            card_instance_id: Some(format!("ctrl-{}", c.control_index)),
            target_actor_id: None,
            legal,
            provenance: FieldProvenance::observed("w101-combat-log", 0, 1.0),
        });
    }

    let ui_tree_nodes: Vec<UiTreeNodeRef> = read
        .combat_context
        .controls
        .iter()
        .map(|ctrl| UiTreeNodeRef {
            node_id: format!("ctrl-{}", ctrl.index),
            parent_id: None,
            name: ctrl.name.clone().unwrap_or_default(),
            kind: ctrl.kind.clone().unwrap_or_else(|| "Unknown".to_string()),
            visible: ctrl.visible.unwrap_or(false),
            enabled: ctrl.enabled.unwrap_or(false),
        })
        .collect();

    let telemetry_obs = NeutralRecordedObservation {
        replay_namespace: ns.clone(),
        binding: binding.clone(),
        clock,
        modalities: ReplayModalityMask {
            pixels: false,
            ui_tree: false,
            telemetry: true,
        },
        in_combat: Some(read.combat_context.planning_visible || read.combat_context.hand_visible),
        entities,
        party_vitals,
        ordered_interrupts: Vec::new(),
        mitigation_expiries: Vec::new(),
        legal_action_candidates,
        ui_tree_nodes: Vec::new(),
        events: Vec::new(),
        field_provenance: BTreeMap::new(),
        raw_unknown_fields: BTreeMap::new(),
    };

    let ui_tree_obs = (!ui_tree_nodes.is_empty()).then(|| NeutralRecordedObservation {
        replay_namespace: ns,
        binding: binding.clone(),
        clock,
        modalities: ReplayModalityMask {
            pixels: false,
            ui_tree: true,
            telemetry: false,
        },
        in_combat: Some(read.combat_context.planning_visible || read.combat_context.hand_visible),
        entities: Vec::new(),
        party_vitals: Vec::new(),
        ordered_interrupts: Vec::new(),
        mitigation_expiries: Vec::new(),
        legal_action_candidates: Vec::new(),
        ui_tree_nodes,
        events: Vec::new(),
        field_provenance: BTreeMap::new(),
        raw_unknown_fields: BTreeMap::new(),
    });

    Ok(RecordedFrameRecord {
        frame_id: format!("read-{revision}-{}", read.observed_utc_ticks),
        clock,
        binding,
        asset_ids: vec![asset_id.to_string()],
        pixel_observation: None,
        ui_tree_observation: ui_tree_obs,
        telemetry_observation: Some(telemetry_obs),
        raw_unknown_fields: BTreeMap::new(),
        scorer_truth,
    })
}

fn project_read_to_recording_manifest(
    value: &Value,
    raw_bytes: &[u8],
    relative_path: &str,
) -> Result<maelstrom_core::recording_env::RecordingManifest> {
    use maelstrom_core::recording_env::{
        RecordedAssetKind, RecordedAssetRef, RecordingManifest, ViewportMetadata,
    };

    let read = parse(value)?;
    let duel_id = read.combat_context.duel_candidates.id.trim();
    if duel_id.is_empty() {
        return Err("duel_id is empty".into());
    }
    let session_id = format!("w101-duel-{duel_id}");
    let frame = build_frame_from_read(&read, &session_id, 1, 0, "planning-read-0", None)?;
    let sha256 = maelstrom_core::virtual_patch::sha256_hex(raw_bytes);

    Ok(RecordingManifest {
        schema_version: 1,
        session_id,
        target_window_id: frame.binding.target_window_id.clone(),
        game_id: "wizard101".to_string(),
        viewport: ViewportMetadata {
            width: 1280,
            height: 720,
            dpi: 96,
            build_id: read
                .gear_id
                .clone()
                .unwrap_or_else(|| "unknown-w101-build".to_string()),
            schema_version: 1,
        },
        assets: vec![RecordedAssetRef {
            asset_id: "planning-read-0".to_string(),
            relative_path: relative_path.to_string(),
            sha256,
            kind: RecordedAssetKind::TelemetrySnapshot,
            byte_len: raw_bytes.len() as u64,
        }],
        frames: vec![frame],
    })
}

fn project_bundle_to_recording_manifest(
    bundle: &Value,
    raw_bytes: &[u8],
    relative_path: &str,
) -> Result<maelstrom_core::recording_env::RecordingManifest> {
    use maelstrom_core::recording_env::{
        RecordedAssetKind, RecordedAssetRef, RecordingManifest, ScorerTruthLabel, ViewportMetadata,
    };

    let before = parse(&bundle["before"])?;
    let after = parse(&bundle["after"])?;
    let before_round = before.numbered_round()?;
    let after_round = after.numbered_round()?;
    let later = (!bundle["later"].is_null())
        .then(|| parse(&bundle["later"]))
        .transpose()?;

    let same_duel = |read: &Read| {
        read.target == before.target
            && read.duel().id == before.duel().id
            && read.player().owner_id == before.player().owner_id
    };
    if !same_duel(&after)
        || before_round.checked_add(1) != Some(after_round)
        || before.observed_utc_ticks >= after.observed_utc_ticks
        || later.as_ref().is_some_and(|read| {
            !same_duel(read)
                || read.duel().round.is_none()
                || after_round.checked_add(1) != read.duel().round
                || after.observed_utc_ticks >= read.observed_utc_ticks
        })
    {
        return Err("Bundle frames fail monotonic/same-duel consistency checks".into());
    }

    let duel_id = before.duel().id.trim();
    let session_id = format!("w101-bundle-{duel_id}");
    let before_ms = before.observed_utc_ticks / 10_000;
    let after_ms = after.observed_utc_ticks / 10_000;

    // A cast that names a different duel or round than `before` must not become scorer truth.
    let cast = &bundle["cast"];
    if cast.get("maelstromCast").is_some()
        && (cast.get("duelId").and_then(Value::as_str) != Some(duel_id)
            || cast.get("round").and_then(Value::as_u64) != Some(u64::from(before_round)))
    {
        return Err("Bundle cast does not match the before frame's duel and round".into());
    }

    // Extract out-of-band scorer truth from `cast` when present (strictly stripped on import).
    // `observed_outcome` is "ongoing" at a 1-turn horizon because `after` is checked above to be
    // the same duel one round later. Recorded legal candidates carry no target, so a filmed
    // target can never be matched by a receipt yet.
    let scorer_truth = cast
        .get("maelstromCast")
        .and_then(|c| c.as_object())
        .and_then(|cast_obj| {
            let spell_id = cast_obj.get("spellId").and_then(|v| v.as_u64())?;
            let ctrl = cast_obj.get("controlIndex").and_then(|v| v.as_u64())?;
            let target = cast_obj
                .get("targetOwnerId")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            Some(ScorerTruthLabel {
                decision_time_ms: before_ms,
                filmed_action_id: format!("spell:{spell_id}:ctrl:{ctrl}"),
                filmed_target_actor_id: target,
                observed_outcome: "ongoing".to_string(),
                horizon_turns: 1,
            })
        });

    let f_before =
        build_frame_from_read(&before, &session_id, 1, 0, "combat-bundle-0", scorer_truth)?;
    let f_after = build_frame_from_read(
        &after,
        &session_id,
        2,
        after_ms.saturating_sub(before_ms),
        "combat-bundle-0",
        None,
    )?;
    let mut frames = vec![f_before, f_after];
    if let Some(ref later_read) = later {
        let later_ms = later_read.observed_utc_ticks / 10_000;
        frames.push(build_frame_from_read(
            later_read,
            &session_id,
            3,
            later_ms.saturating_sub(after_ms),
            "combat-bundle-0",
            None,
        )?);
    }

    let sha256 = maelstrom_core::virtual_patch::sha256_hex(raw_bytes);
    let target_window_id = frames[0].binding.target_window_id.clone();
    Ok(RecordingManifest {
        schema_version: 1,
        session_id,
        target_window_id,
        game_id: "wizard101".to_string(),
        viewport: ViewportMetadata {
            width: 1280,
            height: 720,
            dpi: 96,
            build_id: before
                .gear_id
                .clone()
                .unwrap_or_else(|| "unknown-w101-build".to_string()),
            schema_version: 1,
        },
        assets: vec![RecordedAssetRef {
            asset_id: "combat-bundle-0".to_string(),
            relative_path: relative_path.to_string(),
            sha256,
            kind: RecordedAssetKind::TelemetrySnapshot,
            byte_len: raw_bytes.len() as u64,
        }],
        frames,
    })
}

fn export_recording_bundle(
    bundle_path: &std::path::Path,
    out_path: &std::path::Path,
) -> Result<()> {
    let mut data = Vec::new();
    const LIMIT: u64 = 8 * 1024 * 1024;
    File::open(bundle_path)?
        .take(LIMIT + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("Saved evidence exceeded 8 MiB".into());
    }
    let value: Value = serde_json::from_slice(&data)?;
    let rel = bundle_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("combat-bundle.json");
    let manifest = project_bundle_to_recording_manifest(&value, &data, rel)?;
    std::fs::write(out_path, serde_json::to_string_pretty(&manifest)?)?;
    Ok(())
}

fn export_recording_env(read_path: &std::path::Path, out_path: &std::path::Path) -> Result<()> {
    let mut data = Vec::new();
    const LIMIT: u64 = 8 * 1024 * 1024;
    File::open(read_path)?
        .take(LIMIT + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("Saved evidence exceeded 8 MiB".into());
    }
    let value: Value = serde_json::from_slice(&data)?;
    let rel = read_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("planning-read.json");
    let manifest = project_read_to_recording_manifest(&value, &data, rel)?;
    std::fs::write(out_path, serde_json::to_string_pretty(&manifest)?)?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [mode, read, binding, globe] = args.as_slice() {
        if mode == "--review-party-hand" {
            return party::run(read.as_ref(), binding.as_ref(), globe.as_ref());
        }
    }
    if let [mode, hand, stress] = args.as_slice() {
        if mode == "--scenario-hand" {
            return scenarios::run(hand.as_ref(), stress.as_ref());
        }
    }
    if let [mode, read_path, out_path] = args.as_slice() {
        if mode == "--export-recording-env" {
            return export_recording_env(read_path.as_ref(), out_path.as_ref());
        }
        if mode == "--export-recording-bundle" {
            return export_recording_bundle(read_path.as_ref(), out_path.as_ref());
        }
    }
    let (args, samples) = match args.as_slice() {
        [args @ .., flag, file]
            if args.first().is_some_and(|mode| mode == "--predict-hand")
                && flag == "--survival-samples" =>
        {
            (args, Some(scenarios::load_samples(file.as_ref())?))
        }
        args => (args, None),
    };
    let (single, path, profile) = match args {
        [bundle] => (false, bundle, None),
        [mode, path] if mode == "--predict-hand" => (true, path, None),
        [mode, path, flag, file] if mode == "--predict-hand" => {
            let mode = match flag.to_str() {
                Some("--bound-profile") => ProfileMode::Bound,
                Some("--what-if-profile") => ProfileMode::WhatIf,
                _ => return Err("Expected --bound-profile or --what-if-profile".into()),
            };
            let mut bytes = Vec::new();
            File::open(file)?.take(65537).read_to_end(&mut bytes)?;
            if bytes.len() > 65536 {
                return Err("Profile exceeded 64 KiB".into());
            }
            let mut document: Value = serde_json::from_slice(&bytes)?;
            let profile = document.get_mut("combat_profile").map(Value::take).unwrap_or(document);
            (true, path, Some((serde_json::from_value::<CombatProfile>(profile)?, mode)))
        }
        _ => return Err("Expected <bundle> or --predict-hand <planning-read> [--bound-profile|--what-if-profile <profile>] [--survival-samples <historical-losses>]".into()),
    };
    let mut data = Vec::new();
    const LIMIT: u64 = 8 * 1024 * 1024;
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("Saved evidence exceeded 8 MiB".into());
    }
    let input = serde_json::from_slice(&data)?;
    let report = if single {
        forecast_with_survival(
            &parse(&input)?,
            profile.as_ref().map(|(p, mode)| (p, *mode)),
            samples.as_deref(),
        )
    } else {
        project(&input)?
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn planning_read(castable: Value) -> Value {
        json!({
            "Target": {}, "ObservedUtcTicks": 1, "CleanupConfirmed": true,
            "CombatContext": {
                "PlanningVisible": true, "HandVisible": true,
                "DuelCandidates": {"DuelId": "duel", "Status": "matched", "Phase": "planning",
                    "Round": 1, "ParticipantOwnerIds": ["wizard", "enemy"]},
                "FieldCandidates": {
                    "Rejected": [],
                    "Participants": [
                        {"OwnerId": "wizard", "IsPlayer": true, "TemplateId": "a", "TeamId": 0,
                            "SchoolId": 2343174, "Health": 100, "MaxHealth": 100, "HealthHidden": false, "Pips": null},
                        {"OwnerId": "enemy", "IsPlayer": false, "TemplateId": "b", "TeamId": 1,
                            "SchoolId": 2330892, "Health": 200, "MaxHealth": 200, "HealthHidden": false, "Pips": null}
                    ],
                    "Cards": [{"ControlIndex": 1, "SpellId": 42, "TemplateId": 84, "TemplateName": "Hit", "SchoolId": 2343174,
                        "CheckedCandidate": false, "CastableCandidate": castable, "GrayedCandidate": false,
                        "Effects": [{"EffectType": 1, "Target": 8, "SchoolId": 2343174, "Parameter": 100, "Rounds": 0}]}]
                },
                "Controls": [{"Index": 1, "Name": "Card1", "Kind": "hand-descendant", "Visible": true, "Enabled": true}]
            }
        })
    }

    #[test]
    fn paired_prompt_resolves_missing_selection_for_only_its_own_hand() {
        let mut raw = planning_read(json!(true));
        raw["CombatContext"]["FieldCandidates"]["Cards"][0]["CheckedCandidate"] = Value::Null;
        raw["SelectionPrompt"] = json!({
            "Mode":"select-discard", "Duel":"duel", "Round":1, "Wizard":"wizard",
            "TreeUtcTicks":1, "FrameUtcTicks":1
        });
        assert!(forecast(&parse(&raw).unwrap())["proposal"].is_object());
        for (field, value) in [
            ("Mode", json!("enchant-target")),
            ("Mode", json!("combatant-target")),
            ("Mode", json!("hover")),
            ("TreeUtcTicks", json!(2)),
            ("FrameUtcTicks", json!(1_500_002)),
            ("Round", json!(2)),
            ("Duel", json!("other")),
            ("Wizard", json!("enemy")),
        ] {
            let mut other = raw.clone();
            other["SelectionPrompt"][field] = value;
            assert!(
                forecast(&parse(&other).unwrap())["proposal"].is_null(),
                "{field}"
            );
        }
        raw["CombatContext"]["FieldCandidates"]["Cards"][0]["CheckedCandidate"] = json!(true);
        assert!(forecast(&parse(&raw).unwrap())["proposal"].is_null());
    }

    #[test]
    fn colossal_projects_recorded_dragon_split_and_requires_a_fresh_target() {
        let mut raw = planning_read(json!(true));
        let ctx = &mut raw["CombatContext"];
        let cards = ctx["FieldCandidates"]["Cards"].as_array_mut().unwrap();
        cards[0]["Treasure"] = json!(false);
        cards[0]["EnchantmentId"] = json!(0);
        let effect = |kind, target, amount, rounds, school| {
            json!({
                "EffectType":kind,"Target":target,"SchoolId":school,"Parameter":amount,"Rounds":rounds
            })
        };
        cards[0]["Effects"] = json!([
            effect(1, 5, 540, 0, 2343174),
            effect(76, 5, 435, 3, 2343174)
        ]);
        let mut modifier = cards[0].clone();
        modifier["ControlIndex"] = json!(2);
        modifier["SpellId"] = json!(43);
        modifier["TemplateName"] = json!("Colossal");
        modifier["Effects"] = json!([effect(52, 1, 275, 0, 80289)]);
        cards.push(modifier);
        ctx["Controls"]
            .as_array_mut()
            .unwrap()
            .push(json!({"Index":2,"Visible":true,"Enabled":true}));
        let forecast_plan = |raw: &Value| {
            forecast(&parse(raw).unwrap())["preparation"]["damageEnchantmentPlan"].clone()
        };
        let plan = forecast_plan(&raw);
        let branch = &plan["branches"][0];
        assert_eq!(branch["hitAfter"], 677.0);
        assert_eq!(branch["dotAfter"]["total"], 572);
        assert_eq!(branch["dotAfter"]["rounds"], 3);
        assert_eq!(branch["targetInstance"], 42);
        for (field, value) in [
            ("Treasure", json!(true)),
            ("EnchantmentId", json!(485049421)),
            ("GrayedCandidate", json!(true)),
        ] {
            let mut changed = raw.clone();
            changed["CombatContext"]["FieldCandidates"]["Cards"][0][field] = value;
            assert!(forecast_plan(&changed).is_null());
        }
    }

    #[test]
    fn preparation_uses_only_complete_school_pip_evidence() {
        let mut raw = planning_read(json!(true));
        let enemy = &mut raw["CombatContext"]["FieldCandidates"]["Participants"][1];
        enemy["SchoolPipsKnown"] = json!(true);
        enemy["Pips"] = json!({"Generic":1,"Power":2,"Fire":1,"Ice":0,"Storm":0,
            "Myth":0,"Life":0,"Death":0,"Balance":0,"Shadow":1});
        let read = parse(&raw).unwrap();
        let recorded = &read.combat_context.field_candidates.participants[1];
        assert_eq!(recorded.base_model(1).unwrap().enemy_effective_pips, 7);
        assert_eq!(
            forecast(&read)["preparation"]["participants"][1]["ownSchoolPipCapacity"],
            7
        );
        for (field, value) in [("Fire", Value::Null), ("Fire", json!(6))] {
            raw["CombatContext"]["FieldCandidates"]["Participants"][1]["Pips"][field] = value;
            assert!(parse(&raw)
                .unwrap()
                .combat_context
                .field_candidates
                .participants[1]
                .own_school_capacity()
                .is_none());
        }
    }

    #[test]
    fn live_and_replayed_pip_keys_give_the_same_enemy_pressure() {
        // Ice opponent in the third recorded party duel. Its shadow pip is separate.
        let raw = json!({
            "OwnerId":"1","TemplateId":"2","TeamId":1,"IsPlayer":false,"SchoolId":72777,
            "Health":400,"MaxHealth":400,"HealthHidden":false,"SchoolPipsKnown":true,
            "Pips":{"generic":2,"power":1,"balance":0,"death":0,"fire":0,"ice":0,
                    "life":0,"myth":0,"storm":0,"shadow":1}
        });
        let mut enemy: Participant = serde_json::from_value(raw).unwrap();
        assert_eq!(enemy.own_school_capacity(), Some(4));
        assert_eq!(enemy.base_model(0).unwrap().enemy_effective_pips, 4);
        enemy.pips = json!({"Generic":2,"Power":1,"Balance":0,"Death":0,"Fire":0,
            "Ice":0,"Life":0,"Myth":0,"Storm":0,"Shadow":1});
        assert_eq!(enemy.own_school_capacity(), Some(4));
        enemy.pips["power"] = json!(0);
        assert_eq!(enemy.own_school_capacity(), None);
        enemy.pips.as_object_mut().unwrap().remove("Power");
        enemy.pips.as_object_mut().unwrap().remove("Ice");
        assert_eq!(enemy.own_school_capacity(), None);
    }

    #[test]
    fn periodic_branches_preserve_time_targets_and_unknown_riders() {
        let mut raw = planning_read(json!(true));
        let effect = |kind, target, amount, rounds| {
            json!({
                "EffectType":kind,"Target":target,"SchoolId":2343174,"Parameter":amount,"Rounds":rounds
            })
        };
        let effects = &mut raw["CombatContext"]["FieldCandidates"]["Cards"][0]["Effects"];
        *effects = json!([
            effect(77, 11, 240, 3),
            effect(1, 5, 55, 0),
            effect(3, 11, 40, 0),
            effect(76, 5, 345, 3)
        ]);
        let read = parse(&raw).unwrap();
        let branch = candidate_receipt(&read, 0, &read.combat_context.field_candidates.cards[0]);
        assert_eq!(
            branch["baseEffectsOnResolution"]["targetMode"],
            "all-enemies"
        );
        assert_eq!(
            branch["baseEffectsOnResolution"]["targets"][0]["baseHealthAfterHit"],
            145
        );
        assert_eq!(
            branch["baseEffectsOnResolution"]["delayedDamage"]["baseTotalPerTarget"],
            345
        );
        assert_eq!(branch["casterHealing"]["subjectId"], "wizard");
        assert_eq!(branch["casterHealing"]["overTime"]["total"], 240);
        assert!(branch["healthAtNextHand"].is_null());
        raw["CombatContext"]["FieldCandidates"]["Cards"][0]["Effects"][0]["Target"] = json!(17);
        assert!(forecast(&parse(&raw).unwrap())["proposal"].is_null());
    }

    #[test]
    fn incomplete_castability_waits_without_losing_the_observed_card() {
        for value in [json!(false), Value::Null] {
            let read = parse(&planning_read(value.clone())).unwrap();
            assert_eq!(read.state()["hand"][0]["castabilityObserved"], value);
            assert!(read.state()["hand"][0]["numericPipCost"].is_null());
            assert_eq!(forecast(&read)["support"], "waiting");
            assert!(forecast(&read)["proposal"].is_null());
        }
    }

    #[test]
    fn missing_round_forecasts_only_a_complete_and_bound_hand() {
        let mut raw = planning_read(json!(true));
        raw["CombatContext"]["DuelCandidates"]
            .as_object_mut()
            .unwrap()
            .remove("Round");
        for missing in [raw.clone(), {
            let mut null_round = raw.clone();
            null_round["CombatContext"]["DuelCandidates"]["Round"] = Value::Null;
            null_round
        }] {
            let advice = forecast(&parse(&missing).unwrap());
            assert_eq!(advice["proposal"]["instanceId"], 42);
            assert_eq!(advice["basis"].get("round"), Some(&Value::Null));
            assert_eq!(advice["coach"]["context"].get("round"), Some(&Value::Null));
            assert_eq!(advice["dispatchAuthorized"], false);
        }
        let mut partial = raw.clone();
        partial["CombatContext"]["Controls"].as_array_mut().unwrap().push(
            json!({"Index": 2, "Name": "Card2", "Kind": "hand-descendant", "Visible": true, "Enabled": true})
        );
        assert_eq!(
            forecast(&parse(&partial).unwrap())["reason"],
            "planning-hand-incomplete"
        );
        partial["CombatContext"]["Controls"]
            .as_array_mut()
            .unwrap()
            .pop();
        partial["CombatContext"]["FieldCandidates"]["Rejected"] = json!([{"Kind":"participant"}]);
        assert!(forecast(&parse(&partial).unwrap())["proposal"].is_null());
        raw["CombatContext"]["DuelCandidates"]["ParticipantOwnerIds"] = json!(["wizard"]);
        assert!(parse(&raw).is_err());
        raw["CombatContext"]["DuelCandidates"]["ParticipantOwnerIds"] = json!(["wizard", "enemy"]);
        raw["CombatContext"]["DuelCandidates"]["Round"] = json!(0);
        assert!(parse(&raw).is_err());
    }

    #[test]
    fn any_checked_or_unknown_selection_withholds_the_entire_forecast() {
        let mut raw = planning_read(json!(true));
        let ctx = &mut raw["CombatContext"];
        let mut other = ctx["FieldCandidates"]["Cards"][0].clone();
        other["SpellId"] = json!(43);
        other["ControlIndex"] = json!(2);
        ctx["FieldCandidates"]["Cards"]
            .as_array_mut()
            .unwrap()
            .push(other);
        ctx["Controls"].as_array_mut().unwrap().push(
            json!({"Index": 2, "Name": "Card2", "Kind": "hand-descendant", "Visible": true, "Enabled": true})
        );
        for round in [json!(1), Value::Null] {
            raw["CombatContext"]["DuelCandidates"]["Round"] = round;
            for checked in [json!(true), Value::Null] {
                raw["CombatContext"]["FieldCandidates"]["Cards"][1]["CheckedCandidate"] = checked;
                let report = forecast(&parse(&raw).unwrap());
                assert_eq!(report["reason"], "hand-selection-unconfirmed");
                assert!(report["proposal"].is_null());
                assert_eq!(report["candidates"], json!([]));
            }
        }
        raw["CombatContext"]["FieldCandidates"]["Cards"][1]["CheckedCandidate"] = json!(false);
        raw["CombatContext"]["FieldCandidates"]["SelectedCard"] = json!(43);
        assert_eq!(
            forecast(&parse(&raw).unwrap())["reason"],
            "hand-selection-unconfirmed"
        );
    }

    #[test]
    fn observed_castability_supports_advice_without_filling_in_cost() {
        let read = parse(&planning_read(json!(true))).unwrap();
        let proposal = forecast(&read);
        assert_eq!(proposal["support"], "base-model-advisory");
        assert_eq!(proposal["proposal"]["instanceId"], 42);
        assert_eq!(proposal["proposal"]["target"]["subject"], "enemy");
        assert_eq!(proposal["coach"]["context"]["round"], 1);
        assert_eq!(proposal["coach"]["actorSubjectId"], "wizard");
        assert_eq!(proposal["coach"]["cardSubjectId"], "spell:42");
        let card = &read.combat_context.field_candidates.cards[0];
        let model = card.model(0, read.player().school_id).unwrap();
        assert!(model.pip_cost_unknown);
        assert!(read.state()["hand"][0]["numericPipCost"].is_null());
        assert!(read.state()["participants"][0]["pips"].is_null());
    }

    #[test]
    fn every_instance_has_a_prediction_or_a_known_reason_to_wait() {
        let mut raw = planning_read(json!(true));
        let mut unknown = raw["CombatContext"]["FieldCandidates"]["Cards"][0].clone();
        unknown["SpellId"] = json!(43);
        unknown["ControlIndex"] = json!(2);
        unknown["Effects"][0]["EffectType"] = json!(65535);
        raw["CombatContext"]["FieldCandidates"]["Cards"]
            .as_array_mut()
            .unwrap()
            .push(unknown);
        raw["CombatContext"]["Controls"]
            .as_array_mut()
            .unwrap()
            .push(json!({"Index":2,"Visible":true,"Enabled":true}));
        let report = forecast(&parse(&raw).unwrap());
        assert_eq!(report["basis"]["observedUtcTicks"], "1");
        let hand = report["candidates"].as_array().unwrap();
        assert_eq!(hand.len(), 2);
        let target = &hand[0]["baseEffectsOnResolution"]["targets"][0];
        assert_eq!(target["subjectId"], "enemy");
        assert_eq!(target["baseHealthAfterHit"], 100);
        assert!(hand[0]["healthAtNextHand"].is_null());
        assert_eq!(hand[1]["status"], "effects-unmodeled");
        raw["CombatContext"]["FieldCandidates"]["Cards"][1]["ControlIndex"] = json!(1);
        assert!(forecast(&parse(&raw).unwrap())["proposal"].is_null());
    }

    #[test]
    fn score_only_the_matched_action_and_preserve_unknown_causes() {
        let raw = planning_read(json!(true));
        let before = parse(&raw).unwrap();
        let mut next = raw.clone();
        next["CombatContext"]["FieldCandidates"]["Participants"][1]["Health"] = json!(65);
        next["CombatContext"]["DuelCandidates"]["Round"] = json!(2);
        let after = parse(&next).unwrap();
        let cast = json!({"maelstromCast":{"spell":{"instanceId":42},"targets":[{"subjectId":"enemy","damage":135}]}});
        let compare = compare_round(&cast, &Value::Null, &before, &after, &Value::Null).unwrap();
        let score = &compare["baseCast"]["predictionComparison"];
        assert_eq!(score["targets"][0]["observedMinusBase"], 35);
        assert!(score["differenceAttribution"].is_null());
        assert!(compare["counterfactualNextRound"].is_null());
    }

    #[test]
    fn progress_without_a_cast_record_preserves_unknowns() {
        let before = planning_read(json!(true));
        let mut after = before.clone();
        after["ObservedUtcTicks"] = json!(2);
        after["CombatContext"]["DuelCandidates"]["Round"] = json!(2);
        let mut bundle = json!({
            "cast": {"schemaVersion": 1, "duelId": "duel", "round": 1, "clientBuild": null},
            "turn": {"target": {}},
            "before": before, "after": after,
            "openings": [{"duelId": "duel", "read": before}]
        });
        let replay = project(&bundle).unwrap();
        assert_eq!(replay["present"]["round"], 2);
        assert!(replay["past"]["cast"].is_null());
        assert!(replay["future"]["damageOverTime"].is_null());
        assert!(replay["holdout"].is_null());
        for slot in ["before", "after"] {
            let mut missing = bundle.clone();
            missing[slot]["CombatContext"]["DuelCandidates"]["Round"] = Value::Null;
            assert!(project(&missing).is_err());
        }
        let mut missing_opening = bundle.clone();
        missing_opening["openings"][0]["read"]["CombatContext"]["DuelCandidates"]["Round"] =
            Value::Null;
        assert!(project(&missing_opening).is_err());
        let mut invalid_later = bundle.clone();
        invalid_later["later"] = bundle["after"].clone();
        invalid_later["later"]["ObservedUtcTicks"] = json!(3);
        invalid_later["later"]["CombatContext"]["DuelCandidates"]["Round"] = Value::Null;
        assert!(project(&invalid_later).is_err());
        let mut stale = bundle.clone();
        stale["after"]["ObservedUtcTicks"] = stale["before"]["ObservedUtcTicks"].clone();
        assert!(project(&stale).is_err());
        bundle["after"]["CombatContext"]["DuelCandidates"]["DuelId"] = json!("another-duel");
        assert!(project(&bundle).is_err());
    }

    #[test]
    fn exports_planning_read_into_verified_recording_manifest() {
        use maelstrom_core::recording_env::{RecordedEncounterProvider, ReplayProviderMode};
        use std::collections::BTreeMap;

        let read = planning_read(json!(true));
        let raw = serde_json::to_vec(&read).expect("serialize read");
        let manifest = project_read_to_recording_manifest(&read, &raw, "planning-read.json")
            .expect("manifest");
        let mut hashes = BTreeMap::new();
        hashes.insert(
            "planning-read-0".to_string(),
            maelstrom_core::virtual_patch::sha256_hex(&raw),
        );
        let provider = RecordedEncounterProvider::import(manifest, &hashes).expect("import");
        assert!(!provider.namespace().allows_physical_dispatch());
        let obs = provider
            .observe_up_to(
                provider.virtual_time_ms(),
                ReplayProviderMode::TelemetryOnly,
            )
            .expect("telemetry obs");
        assert!(obs.modalities.telemetry && !obs.modalities.pixels);
        assert!(!obs.entities.is_empty());
    }

    #[test]
    fn exports_multi_frame_bundle_with_causal_separation_and_rejects_bad_bundles() {
        use maelstrom_core::recording_env::{RecordedEncounterProvider, ReplayProviderMode};
        use std::collections::BTreeMap;

        let mut before = planning_read(json!(true));
        before["ObservedUtcTicks"] = json!(10_000_000);
        let mut after = before.clone();
        after["ObservedUtcTicks"] = json!(25_000_000);
        after["CombatContext"]["DuelCandidates"]["Round"] = json!(2);
        let mut later = after.clone();
        later["ObservedUtcTicks"] = json!(40_000_000);
        later["CombatContext"]["DuelCandidates"]["Round"] = json!(3);

        let bundle = json!({
            "cast": { "schemaVersion": 1, "duelId": "duel", "round": 1, "maelstromCast": { "spellId": 1, "controlIndex": 0 } },
            "before": before,
            "after": after,
            "later": later,
        });
        let raw = serde_json::to_vec(&bundle).expect("serialize bundle");
        let manifest = project_bundle_to_recording_manifest(&bundle, &raw, "bundle.json")
            .expect("bundle manifest");
        assert_eq!(manifest.frames.len(), 3);
        assert_eq!(manifest.frames[1].clock.gap_ms, 1500);
        assert_eq!(manifest.frames[2].clock.gap_ms, 1500);
        assert!(manifest.frames[0].scorer_truth.is_some());

        let mut hashes = BTreeMap::new();
        hashes.insert(
            "combat-bundle-0".to_string(),
            maelstrom_core::virtual_patch::sha256_hex(&raw),
        );
        let provider = RecordedEncounterProvider::import(manifest, &hashes).expect("import");
        // Causal barrier: observing at before_ms (1000) returns round 1 (revision 1), not round 2.
        let obs1 = provider
            .observe_up_to(1000, ReplayProviderMode::TelemetryOnly)
            .expect("obs1");
        assert_eq!(obs1.binding.round, Some(1));
        assert_eq!(obs1.binding.revision, 1);

        // Negative: non-monotonic timestamps fail closed.
        let mut bad_time = bundle.clone();
        bad_time["after"]["ObservedUtcTicks"] = bad_time["before"]["ObservedUtcTicks"].clone();
        assert!(project_bundle_to_recording_manifest(&bad_time, &raw, "bad.json").is_err());

        // Negative: cross-duel mismatch fails closed.
        let mut bad_duel = bundle.clone();
        bad_duel["after"]["CombatContext"]["DuelCandidates"]["DuelId"] = json!("other-duel");
        assert!(project_bundle_to_recording_manifest(&bad_duel, &raw, "bad.json").is_err());

        // Negative: a cast from another duel or round cannot become scorer truth.
        for (key, value) in [("duelId", json!("other-duel")), ("round", json!(2))] {
            let mut bad_cast = bundle.clone();
            bad_cast["cast"][key] = value;
            let err = project_bundle_to_recording_manifest(&bad_cast, &raw, "bad.json")
                .expect_err("mismatched cast must fail");
            assert!(err.to_string().contains("cast does not match"), "{err}");
        }
    }
}
