//! Read-only projection of hash-pinned Wizard101 replay evidence. Invoked by the native scheduler.

#[path = "combat_log/party.rs"]
mod party;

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
    CombatCardCandidate, CombatPips, CombatTurnEvaluator, CombatantState, MagicSchool, SpellCardType,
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
    round: u32,
    participant_owner_ids: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Fields {
    selected_card: Option<Value>,
    cards: Vec<Card>,
    participants: Vec<Participant>,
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
    school_id: u32,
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
        Some(number) => number,
        None => evidence
            .ok_or("Recorded duel round is missing")?
            .checked_hand_round(read.observed_utc_ticks)?
            .ok_or("Missing saved hand for round recovery")?,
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
    let players = ctx.field_candidates.participants.iter().filter(|p| p.is_player).count();
    if !read.cleanup_confirmed
        || !ctx.planning_visible
        || !ctx.hand_visible
        || ctx.duel_candidates.status != "matched"
        || ctx.duel_candidates.phase != "planning"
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
                && prompt.round == read.duel().round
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

    fn player(&self) -> &Participant {
        if let Some(index) = self.reviewed_party_actor {
            return &self.combat_context.field_candidates.participants[index];
        }
        self.combat_context
            .field_candidates
            .participants
            .iter()
            .find(|p| p.is_player)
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
        if let Some(heal) = self.direct_friendly_heal() {
            return Some(model(SpellCardType::HealSelf).with_heal(f64::from(heal.parameter)));
        }
        if let [effect] = effects {
            if effect.effect_type == 1
                && effect.target == 8
                && effect.school_id == self.school_id
                && effect.rounds == 0
                && effect.parameter > 0
            {
                return Some(
                    model(SpellCardType::DamageSingle).with_damage(f64::from(effect.parameter)),
                );
            }
        }
        if let [direct, dot] = effects {
            if direct.effect_type == 1
                && direct.target == 5
                && direct.school_id == self.school_id
                && direct.rounds == 0
                && direct.parameter > 0
                && dot.effect_type == 76
                && dot.target == 5
                && dot.school_id == self.school_id
                && dot.parameter > 0
                && dot.rounds > 0
            {
                return Some(
                    model(SpellCardType::DamageAoE).with_damage(f64::from(direct.parameter)),
                );
            }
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
    let mut receipt = choose(read, profile);
    if let Some((_, mode)) = profile {
        receipt["profileMode"] = json!(mode);
    }
    receipt["basis"] = json!({
        "duelId": read.duel().id, "wizard": read.player().owner_id, "round": read.duel().round,
        "observedUtcTicks": read.observed_utc_ticks.to_string()
    });
    receipt["dispatchAuthorized"] = json!(false);
    receipt["healPipReserve"] = json!("unknown: numeric card costs and the post-cast pip pool are unverified");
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
        entry["status"] = json!("effects-unmodeled");
        return entry;
    };
    entry["status"] = json!("conditional-base-effects");
    if read.reviewed_party_actor.is_some() && card.direct_friendly_heal().is_some() {
        entry["friendlyHealOptions"] = party::friendly_heal_options(read, model.heal_amount as u32);
    }
    let effects = match model.card_type {
        SpellCardType::DamageSingle | SpellCardType::DamageAoE => {
            let enemies = ctx.field_candidates.participants.iter().filter(|p| {
                p.team_id != actor.team_id && p.visible_health().is_some_and(|hp| hp > 0)
            });
            let impact = card.effects[0].parameter as u32;
            let targets = enemies.map(|p| json!({
                "subjectId": p.owner_id, "baseImmediateHpLoss": impact.min(p.health.unwrap()),
                "baseHealthAfterHit": p.health.unwrap().saturating_sub(impact)
            })).collect::<Vec<_>>();
            let delayed = card.effects.get(1).map(|e|json!({"baseTotalPerTarget": e.parameter, "rounds": e.rounds, "observedTicks": null}));
            json!({"targetMode": if model.card_type == SpellCardType::DamageAoE {"all-enemies"} else {"one-enemy"},
                "targets": targets, "delayedDamage": delayed})
        }
        SpellCardType::BladeSelf => json!({"targetMode":"self","subjectId":actor.owner_id,
            "baseBladePercentForCasterSchool":(model.buff_percentage*100.0).round() as i32,
            "retainedAtNextHand":null}),
        SpellCardType::HealSelf => json!({"targetMode":"self","subjectId":actor.owner_id,
            "baseHeal": model.heal_amount as u32, "baseHealthAfterHeal":actor.visible_health().zip(actor.max_health)
                .filter(|(hp,max)|hp<=max).map(|(hp,max)|hp.saturating_add(model.heal_amount as u32).min(max))}),
        _ => Value::Null,
    };
    entry["baseEffectsOnResolution"] = effects;
    entry
}

fn choose(read: &Read, profile: Option<(&CombatProfile, ProfileMode)>) -> Value {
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
        card_selected: fields
            .cards
            .iter()
            .any(|card| card.checked_candidate == Some(true)),
        player: &player,
        enemies: &enemies,
        hand: &hand,
    };
    let evaluator = CombatTurnEvaluator::new(player.model.school, 0.0);
    let evaluator = match profile {
        Some((p, mode)) => match p.for_observed_hand(&evaluator, &context.wizard_id, &hand, read.gear_id.as_deref(), mode) {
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
    let chosen = hand
        .iter()
        .find(|c| c.subject_id == advice.card_subject_id)
        .expect("coach selected the supplied hand");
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
        || cast["round"] != before.duel().round
        || cast["clientBuild"] != before.target["ImageSha256"]
        || opening.is_empty()
        || opening.len() > 16
        || !same_duel(&after)
        || before.duel().round.checked_add(1) != Some(after.duel().round)
        || before.observed_utc_ticks >= after.observed_utc_ticks
        || later.as_ref().is_some_and(|read| {
            !same_duel(read)
                || after.duel().round.checked_add(1) != Some(read.duel().round)
                || after.observed_utc_ticks >= read.observed_utc_ticks
        })
    {
        return Err("Round evidence belongs to a different context".into());
    }
    let (released_selection, damage_over_time) = reconcile_cast(cast, turn, &before, &after)?;
    let mut duels = BTreeSet::new();
    let openings: Vec<_> = opening.iter().map(|entry| -> Result<Value> {
        let read = parse(&entry["read"])?;
        if read.duel().round != 1 || read.duel().id != entry["duelId"]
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
        round: before.duel().round,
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
        && snapshot["Round"] == before.duel().round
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

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [mode, read, binding, globe] = args.as_slice() {
        if mode == "--review-party-hand" {
            return party::run(read.as_ref(), binding.as_ref(), globe.as_ref());
        }
    }
    let (single, path, profile) = match args.as_slice() {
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
        _ => return Err("Expected <bundle> or --predict-hand <planning-read> [--bound-profile|--what-if-profile <profile>]".into()),
    };
    let mut data = Vec::new();
    const LIMIT: u64 = 8 * 1024 * 1024;
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("Saved evidence exceeded 8 MiB".into());
    }
    let input = serde_json::from_slice(&data)?;
    let report = if single {
        forecast_with_profile(&parse(&input)?, profile.as_ref().map(|(p, mode)| (p, *mode)))
    } else {
        project(&input)?
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    pub(super) fn planning_read(castable: Value) -> Value {
        json!({
            "Target": {}, "ObservedUtcTicks": 1, "CleanupConfirmed": true,
            "CombatContext": {
                "PlanningVisible": true, "HandVisible": true,
                "DuelCandidates": {"DuelId": "duel", "Status": "matched", "Phase": "planning",
                    "Round": 1, "ParticipantOwnerIds": ["wizard", "enemy"]},
                "FieldCandidates": {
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
                "Controls": [{"Index": 1, "Visible": true, "Enabled": true}]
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
            ("Mode", json!("enchant-target")), ("Mode", json!("combatant-target")),
            ("Mode", json!("hover")), ("TreeUtcTicks", json!(2)), ("FrameUtcTicks", json!(1_500_002)),
            ("Round", json!(2)), ("Duel", json!("other")), ("Wizard", json!("enemy")),
        ] {
            let mut other = raw.clone();
            other["SelectionPrompt"][field] = value;
            assert!(forecast(&parse(&other).unwrap())["proposal"].is_null(), "{field}");
        }
        raw["CombatContext"]["FieldCandidates"]["Cards"][0]["CheckedCandidate"] = json!(true);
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
        bundle["after"]["CombatContext"]["DuelCandidates"]["DuelId"] = json!("another-duel");
        assert!(project(&bundle).is_err());
    }
}
