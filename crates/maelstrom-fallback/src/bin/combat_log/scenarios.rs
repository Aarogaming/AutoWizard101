//! Bounded offline scenario evidence loader and stress-action replay runner for `maelstrom-combat-log`.

use super::*;
use maelstrom_core::combat_round::stress_action;
use std::path::Path;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Sample {
    duel: String,
    owner: String,
    round: u32,
    before: u32,
    after: u32,
    net_loss: i64,
}

fn bounded(path: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    File::open(path)?.take(8_388_609).read_to_end(&mut bytes)?;
    if bytes.len() > 8_388_608 {
        return Err("Scenario evidence exceeds 8 MiB".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

pub(super) fn run(hand: &Path, stress: &Path) -> Result<()> {
    let hand = parse(&bounded(hand)?)?;
    let samples: Vec<Sample> = serde_json::from_value(bounded(stress)?)?;
    let report = replay(&hand, &samples)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn validate_samples(owner: &str, samples: &[Sample]) -> Result<()> {
    let mut keys = BTreeSet::new();
    if samples.is_empty()
        || samples.len() > 512
        || samples.iter().any(|s| {
            s.owner != owner
                || s.round == 0
                || s.duel.is_empty()
                || i64::from(s.before) - i64::from(s.after) != s.net_loss
                || !keys.insert((&s.duel, s.round))
        })
    {
        return Err("Expected 1–512 unique, consistent same-wizard round pairs".into());
    }
    Ok(())
}

pub(super) fn load_samples(path: &Path) -> Result<Vec<Sample>> {
    Ok(serde_json::from_value(bounded(path)?)?)
}

/// Rank immediate survival only. Unattributed losses do not establish a ward's
/// school, an opponent's attack order, or any future tick or kill prevention.
pub(super) fn survival_candidates(
    read: &Read,
    hand: &[CombatCoachCard],
    samples: &[Sample],
) -> Result<(BTreeSet<usize>, Value)> {
    let actor = read.player();
    validate_samples(&actor.owner_id, samples)?;
    // Each loss carries a real historical round for the stress resolver. Neither
    // that number nor its successor is an observation of the hand being forecast.
    let mut losses = std::collections::BTreeMap::new();
    for s in samples.iter().filter(|s| s.duel != read.duel().id) {
        let loss = u32::try_from(s.net_loss.max(0))?;
        let (_, count) = losses.entry(loss).or_insert((s.round, 0usize));
        *count += 1;
    }
    let count: usize = losses.values().map(|(_, weight)| weight).sum();
    if count == 0 {
        return Err("No independent same-wizard stress samples".into());
    }
    let maximum = actor.max_health.ok_or("Unknown maximum health")?;
    let mut cache = std::collections::BTreeMap::new();
    let mut scores = Vec::new();
    for card in hand {
        let heal = card.model.heal_amount as u32;
        let score = if let Some(score) = cache.get(&heal) {
            *score
        } else {
            let effects = [RoundEffect::Heal {
                target: &actor.owner_id,
                amount: heal,
                maximum,
            }];
            let mut score = [0usize; 2];
            for (&loss, &(round, weight)) in &losses {
                let state = RoundState {
                    round,
                    combatants: vec![Combatant {
                        id: actor.owner_id.clone(),
                        health: actor.visible_health(),
                    }],
                    scheduled: vec![],
                };
                let branches = stress_action(&state, &actor.owner_id, &effects, loss)
                    .map_err(|e| format!("{e:?}"))?;
                for (index, branch) in branches.iter().enumerate() {
                    if branch.combatants[0].health.is_some_and(|hp| hp > 0) {
                        score[index] += weight;
                    }
                }
            }
            cache.insert(heal, score);
            score
        };
        scores.push((card, score));
    }
    // Maximize the weaker order first, then use the stronger order to resolve a tie.
    let rank = |s: [usize; 2]| (s[0].min(s[1]), s[0].max(s[1]));
    let best = scores
        .iter()
        .map(|(_, s)| rank(*s))
        .max()
        .ok_or("No modeled plays")?;
    let allowed = scores
        .iter()
        .filter(|(_, s)| rank(*s) == best)
        .map(|(c, _)| c.model.slot_index)
        .collect();
    let facts=scores.iter().map(|(c,s)|json!({"card":c.subject_id,"name":c.model.name,"actFirst":s[0],"actSecond":s[1]})).collect::<Vec<_>>();
    Ok((
        allowed,
        json!({"samples":count,"excludedSameDuel":samples.len()-count,"scores":facts,
        "basis":"Conditional on resolution. Immediate self-heal only; historical net losses in both orders. Equal survival uses the normal coach."}),
    ))
}

fn replay(read: &Read, samples: &[Sample]) -> Result<Value> {
    let ctx = &read.combat_context;
    let player = read.player();
    validate_samples(&player.owner_id, samples)?;
    if !ctx.hand_unselected() {
        return Err("Expected a fresh unselected hand".into());
    }
    let initial = RoundState {
        round: read.numbered_round()?,
        combatants: ctx
            .field_candidates
            .participants
            .iter()
            .map(|p| Combatant {
                id: p.owner_id.clone(),
                health: p.visible_health(),
            })
            .collect(),
        scheduled: vec![],
    };
    let foes: Vec<_> = ctx
        .field_candidates
        .participants
        .iter()
        .filter(|p| p.team_id != player.team_id && p.visible_health().is_some_and(|v| v > 0))
        .collect();
    if foes.is_empty()
        || foes.len() > 4
        || ctx
            .field_candidates
            .participants
            .iter()
            .any(|p| p.visible_health().is_none() || (!p.is_player && p.team_id == player.team_id))
    {
        return Err("Scenario runner requires a known solo roster".into());
    }
    let forecast = forecast(read);
    let advised = forecast_with_survival(read, None, Some(samples));
    let mut plays = Vec::new();
    let mut enumerate = |name: &str,
                         instance: Option<u32>,
                         preparation: Option<(u32, u32)>,
                         model: Option<&CombatCardCandidate>|
     -> Result<()> {
        let groups: Vec<Vec<&Participant>> = match model.map(|m| m.card_type) {
            Some(SpellCardType::DamageSingle | SpellCardType::DamageOverTime) => {
                foes.iter().map(|p| vec![*p]).collect()
            }
            Some(SpellCardType::DamageAoE) => vec![foes.clone()],
            _ => vec![vec![]],
        };
        for targets in groups {
            let mut effects = Vec::new();
            if let Some(m) = model {
                for t in &targets {
                    effects.push(RoundEffect::Damage {
                        target: &t.owner_id,
                        amount: m.base_damage as u32,
                    });
                    if let Some(dot) = &m.periodic_damage {
                        let inst = instance.ok_or("Missing card instance ID")?;
                        effects.push(RoundEffect::Schedule(ScheduledDamage {
                            id: format!("{inst}-{}", t.owner_id),
                            target: t.owner_id.clone(),
                            total_remaining: dot.total,
                            ticks_remaining: dot.rounds.try_into()?,
                        }));
                    }
                }
                if m.heal_amount > 0.0 {
                    effects.push(RoundEffect::Heal {
                        target: &player.owner_id,
                        amount: m.heal_amount as u32,
                        maximum: player.max_health.ok_or("Unknown max HP")?,
                    });
                }
            }
            let mut outcomes = Vec::with_capacity(samples.len());
            for s in samples {
                let loss = u32::try_from(s.net_loss.max(0))?;
                let states = stress_action(&initial, &player.owner_id, &effects, loss)
                    .map_err(|e| format!("{e:?}"))?;
                let hp = |state: &RoundState| {
                    state
                        .combatants
                        .iter()
                        .find(|p| p.id == player.owner_id)
                        .and_then(|p| p.health)
                };
                outcomes.push(json!({"duel":s.duel,"round":s.round,"stressLoss":loss,"actFirstHp":hp(&states[0]),"actSecondHp":hp(&states[1])}));
            }
            let resolved = resolve_round(
                &initial,
                &player.owner_id,
                PlayerAction::Effects(&effects),
                RoundRemainder::Unknown,
            )
            .map_err(|e| format!("{e:?}"))?;
            plays.push(json!({"name":name,"instance":instance,"enchantInstance":preparation.map(|p|p.0),"enchantTarget":preparation.map(|p|p.1),"enemyTargets":targets.iter().map(|p|&p.owner_id).collect::<Vec<_>>(),
                "selfBladeFraction":model.filter(|m|m.card_type==SpellCardType::BladeSelf).map(|m|m.buff_percentage),
                "universalWardFraction":model.filter(|m|m.card_type==SpellCardType::ShieldSelf).map(|m|m.buff_percentage),
                "selfHealOverTime":model.and_then(|m|m.periodic_self_heal.as_ref()),"resolved":resolved,"stress":outcomes}));
        }
        Ok(())
    };
    let mut preparations = vec![None];
    if let Some(branches) = forecast["preparation"]["damageEnchantmentPlan"]["branches"].as_array()
    {
        for branch in branches {
            let id = u32::try_from(
                branch["modifierInstance"]
                    .as_u64()
                    .ok_or("Missing modifier")?,
            )?;
            let target = u32::try_from(
                branch["targetInstance"]
                    .as_u64()
                    .ok_or("Missing enchant target")?,
            )?;
            let effect = &ctx
                .field_candidates
                .cards
                .iter()
                .find(|c| c.spell_id == id)
                .ok_or("Missing modifier source")?
                .effects[0];
            preparations.push(Some((id, target, u32::try_from(effect.parameter)?)));
        }
    }
    for prep in preparations {
        let pair = prep.map(|(id, target, _)| (id, target));
        enumerate("Pass (reference)", None, pair, None)?;
        for (slot, card) in ctx
            .field_candidates
            .cards
            .iter()
            .enumerate()
            .filter(|(_, c)| observed_control(ctx, c))
        {
            let Some(mut model) = card.model(slot, player.school_id) else {
                continue;
            };
            if let Some((_, target, bonus)) = prep {
                if target == card.spell_id {
                    model = model
                        .with_flat_damage_enchant(bonus)
                        .ok_or("Invalid enchant target")?;
                }
            }
            enumerate(&card.template_name, Some(card.spell_id), pair, Some(&model))?;
        }
    }
    Ok(
        json!({"round":initial.round,"duel":read.duel().id,"actor":player.owner_id,"samples":samples.len(),"plays":plays,
        "baselineCoach":forecast["proposal"],"coach":advised["proposal"],"survival":advised["survival"],"enchantPlan":advised["preparation"]["damageEnchantmentPlan"],"cards":forecast["candidates"],
        "scope":"Solo modeled cast targets and enchant-then-cast branches, conditional on resolution. Pass is a reference for no effect, including a fizzle. Discard/draw, flee, unmodeled effects and future draws are outside this enumeration. Net losses are stress magnitudes, not identified attacks or probabilities. No ward mitigation or ticks are credited against these losses."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_binds_each_cast_to_each_living_enemy_and_retains_sample_identity() {
        let mut raw = super::super::tests::planning_read(json!(true));
        let ps = raw["CombatContext"]["FieldCandidates"]["Participants"]
            .as_array_mut()
            .unwrap();
        let mut second = ps[1].clone();
        second["OwnerId"] = json!("second");
        ps.push(second);
        raw["CombatContext"]["DuelCandidates"]["ParticipantOwnerIds"] =
            json!(["wizard", "enemy", "second"]);
        let read = parse(&raw).unwrap();
        let sample = || Sample {
            duel: "historic".into(),
            owner: "wizard".into(),
            round: 2,
            before: 100,
            after: 50,
            net_loss: 50,
        };
        let report = replay(&read, &[sample()]).unwrap();
        let plays = report["plays"].as_array().unwrap();
        assert_eq!(plays.len(), 3);
        assert_eq!(plays[1]["enemyTargets"], json!(["enemy"]));
        assert_eq!(plays[2]["enemyTargets"], json!(["second"]));
        assert_eq!(plays[2]["stress"][0]["round"], 2);
        assert!(replay(&read, &[sample(), sample()]).is_err());
    }

    #[test]
    fn survival_prefers_a_lifesaving_heal_and_excludes_the_current_encounter() {
        let mut raw = super::super::tests::planning_read(json!(true));
        let fields = &mut raw["CombatContext"]["FieldCandidates"];
        fields["Participants"][0]["Health"] = json!(80);
        let mut heal = fields["Cards"][0].clone();
        heal["SpellId"] = json!(44);
        heal["ControlIndex"] = json!(2);
        heal["TemplateName"] = json!("Heal");
        heal["Effects"] =
            json!([{"EffectType":3,"Target":11,"SchoolId":2330892,"Parameter":40,"Rounds":0}]);
        fields["Cards"].as_array_mut().unwrap().push(heal);
        raw["CombatContext"]["Controls"]
            .as_array_mut()
            .unwrap()
            .push(json!({"Index":2,"Visible":true,"Enabled":true}));
        let read = parse(&raw).unwrap();
        let sample = |duel: &str, loss: u32| Sample {
            duel: duel.into(),
            owner: "wizard".into(),
            round: 1,
            before: 100,
            after: 100 - loss,
            net_loss: i64::from(loss),
        };
        let base = forecast(&read);
        let evaluate = |samples: &[Sample]| forecast_with_survival(&read, None, Some(samples));
        let urgent = evaluate(&[sample("other", 90), sample(&read.duel().id, 50)]);
        assert_eq!(urgent["survival"]["samples"], 1);
        assert_eq!(urgent["survival"]["excludedSameDuel"], 1);
        assert_eq!(urgent["proposal"]["instanceId"], 44);
        assert_ne!(base["proposal"], urgent["proposal"]);
        assert_eq!(
            evaluate(&[sample("other", 50)])["proposal"],
            base["proposal"]
        );
        assert!(evaluate(&[sample(&read.duel().id, 90)])["proposal"].is_null());
    }

    #[test]
    fn universal_self_ward_is_an_option_without_claiming_historical_damage_prevention() {
        let mut raw = super::super::tests::planning_read(json!(true));
        raw["CombatContext"]["FieldCandidates"]["Participants"][0]["Health"] = json!(20);
        let card = &mut raw["CombatContext"]["FieldCandidates"]["Cards"][0];
        card["TemplateName"] = json!("Synthetic universal ward");
        card["SpellType"] = json!("Ward");
        card["SchoolId"] = json!(72777);
        card["Effects"] = json!([{
            "EffectType": 23, "SchoolId": 80289, "Target": 9, "Parameter": -50,
            "Rounds": 0, "ParameterPerRound": 0, "Cloaked": false
        }]);
        let sample = Sample {
            duel: "other".into(),
            owner: "wizard".into(),
            round: 2,
            before: 100,
            after: 70,
            net_loss: 30,
        };
        let report = replay(&parse(&raw).unwrap(), &[sample]).unwrap();
        assert_eq!(report["coach"]["instanceId"], 42);
        assert_eq!(report["coach"]["target"]["subject"], "wizard");
        let effects = &report["cards"][0]["baseEffectsOnResolution"];
        assert_eq!(effects["universalWardPercent"], 50);
        assert_eq!(effects.get("preventedDamage"), Some(&Value::Null));
        assert_eq!(report["plays"][1]["universalWardFraction"], 0.5);
        assert_eq!(report["plays"][1]["stress"], report["plays"][0]["stress"]);
        assert_eq!(report["survival"]["scores"][0]["actFirst"], 0);
        assert_eq!(report["survival"]["scores"][0]["actSecond"], 0);
        for (field, value) in [
            ("SchoolId", json!(2343174)),
            ("EffectType", json!(29)),
            ("Rounds", json!(3)),
            ("Cloaked", Value::Null),
            ("ParameterPerRound", Value::Null),
            ("Parameter", json!(50)),
            ("Target", json!(8)),
        ] {
            let mut changed = raw.clone();
            changed["CombatContext"]["FieldCandidates"]["Cards"][0]["Effects"][0][field] = value;
            let report = forecast(&parse(&changed).unwrap());
            assert!(report["proposal"].is_null());
            assert_eq!(report["candidates"][0]["status"], "effects-unmodeled");
        }
    }

    #[test]
    fn survival_forecast_uses_independent_history_without_numbering_the_hand() {
        let mut raw = super::super::tests::planning_read(json!(true));
        raw["CombatContext"]["DuelCandidates"]["Round"] = Value::Null;
        let read = parse(&raw).unwrap();
        let samples = [Sample {
            duel: "other".into(),
            owner: "wizard".into(),
            round: 17,
            before: 100,
            after: 75,
            net_loss: 25,
        }];
        let report = forecast_with_survival(&read, None, Some(&samples));
        assert_eq!(report["proposal"]["instanceId"], 42);
        assert_eq!(report["survival"]["samples"], 1);
        assert_eq!(report["basis"].get("round"), Some(&Value::Null));
        assert!(replay(&read, &samples).is_err());
    }

    #[test]
    fn timing_and_overheal_change_survival() {
        let state = RoundState {
            round: 1,
            combatants: vec![Combatant {
                id: "a".into(),
                health: Some(755),
            }],
            scheduled: vec![],
        };
        let heal = [RoundEffect::Heal {
            target: "a",
            amount: 40,
            maximum: 5034,
        }];
        let hp = |loss| {
            stress_action(&state, "a", &heal, loss)
                .unwrap()
                .map(|s| s.combatants[0].health.unwrap())
        };
        assert_eq!(hp(775), [20, 0]);
        assert_eq!(hp(858), [0, 0]);
        let mut full = state;
        full.combatants[0].health = Some(5034);
        assert_eq!(
            stress_action(&full, "a", &heal, 100)
                .unwrap()
                .map(|s| s.combatants[0].health),
            [Some(4934), Some(4974)]
        );
    }
}
