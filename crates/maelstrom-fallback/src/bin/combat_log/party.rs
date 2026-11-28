//! Offline PvE party review. The native visual hand binding and the local health-globe
//! OCR must describe the same frame. A nominated wizard ID alone cannot identify the caster.
use super::{forecast, observed_control, parse_with_review, Read, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs::File, io::Read as _, path::Path};

#[derive(Deserialize)]
struct Binding {
    state: String,
    frame: Option<Frame>,
    selection_prompt: Option<Prompt>,
    hand: Option<HandObservation>,
    cards: Vec<BoundCard>,
}

#[derive(Deserialize)]
struct HandObservation {
    context: Option<Context>,
    #[serde(default)]
    instances: Vec<HandInstance>,
}

#[derive(Deserialize)]
struct HandInstance {
    subject_id: String,
    enabled: bool,
}

#[derive(Deserialize)]
struct BoundCard {
    subject_id: String,
    template_name: String,
    enabled: bool,
}

#[derive(Deserialize)]
struct Frame {
    frame_sha256: String,
    context: Context,
    source_utc_ticks: u64,
    actor_subject_id: String,
    client_width: u32,
    client_height: u32,
    planning: bool,
    card_selected: bool,
}

#[derive(Deserialize)]
struct Context {
    snapshot_id: Option<String>,
    observed_ms: Option<u64>,
    wizard_id: String,
    encounter_id: String,
    round: Option<u32>,
}

#[derive(Deserialize)]
struct Prompt {
    mode: String,
    wizard: String,
    duel: String,
    round: Option<u32>,
    tree_utc_ticks: u64,
    frame_utc_ticks: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Globe {
    frame_sha256: String,
    detector: String,
    geometry: Size,
    #[serde(rename = "Status")]
    status: String,
    #[serde(rename = "Matches")]
    matches: Vec<TextMatch>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Size {
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TextMatch {
    text: String,
    normalized: Region,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Region {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

pub(super) struct Evidence {
    binding: Binding,
    globe: Globe,
}

impl Evidence {
    /// Check any supplied hand against its frame. Older bindings can omit the
    /// hand entirely and rely on the duel round and the ordinary actor checks.
    pub(super) fn checked_hand_round(&self, ticks: u64) -> Result<Option<u32>> {
        let Some(hand) = &self.binding.hand else {
            return Ok(None);
        };
        let frame = self
            .binding
            .frame
            .as_ref()
            .ok_or("Missing numbered party frame")?;
        let recorded = hand.context.as_ref().ok_or("Missing saved hand context")?;
        let ctx = &frame.context;
        let number = ctx
            .round
            .filter(|r| *r > 0)
            .ok_or("Saved party round is unknown")?;
        let same_snapshot = ctx
            .snapshot_id
            .as_deref()
            .zip(recorded.snapshot_id.as_deref())
            .is_some_and(|(frame_id, hand_id)| {
                frame_id.len() == 64
                    && frame_id.bytes().all(|c| c.is_ascii_hexdigit())
                    && frame_id.eq_ignore_ascii_case(hand_id)
            });
        if !same_snapshot
            || recorded.wizard_id != ctx.wizard_id
            || recorded.encounter_id != ctx.encounter_id
            || recorded.round != ctx.round
            || recorded.observed_ms != ctx.observed_ms
            || ctx.observed_ms != Some(ticks / 10_000)
            || frame.source_utc_ticks != ticks
        {
            return Err(
                "Saved hand and planning frame describe different or incomplete observations"
                    .into(),
            );
        }
        if !(1..=16).contains(&hand.instances.len())
            || hand.instances.len() != self.binding.cards.len()
        {
            return Err("Saved hand and bound card counts disagree".into());
        }
        let instances: BTreeSet<_> = hand
            .instances
            .iter()
            .map(|c| (&c.subject_id, c.enabled))
            .collect();
        if !self
            .binding
            .cards
            .iter()
            .all(|c| instances.contains(&(&c.subject_id, c.enabled)))
        {
            return Err(
                "Saved hand spell instances or enabled states disagree with bound cards".into(),
            );
        }
        Ok(Some(number))
    }

    fn local_health(&self, frame: &Frame) -> Result<u32> {
        let globe = &self.globe;
        if frame.frame_sha256.len() != 64
            || !frame.frame_sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || !frame.frame_sha256.eq_ignore_ascii_case(&globe.frame_sha256)
            || frame.client_width == 0
            || frame.client_height == 0
            || (frame.client_width, frame.client_height)
                != (globe.geometry.width, globe.geometry.height)
        {
            return Err("Health globe and hand must come from the same saved image".into());
        }
        let [hit] = globe.matches.as_slice() else {
            return Err("Local health globe text is missing or ambiguous".into());
        };
        let area = &hit.normalized;
        // Reviewed Night Orb HUD layout. Limit the match itself, even if image search
        // widened its search to a different HUD region containing the same digits.
        if globe.status != "found"
            || globe.detector != "windows-ocr-exact-text"
            || !(area.w > 0.0
                && area.h > 0.0
                && area.x >= 0.0
                && area.y >= 0.852
                && area.x + area.w <= 0.055
                && area.y + area.h <= 0.947)
            || !hit.text.bytes().all(|b| b.is_ascii_digit())
        {
            return Err("Unverified local health-globe reading".into());
        }
        let health = hit.text.parse::<u32>()?;
        if health == 0 {
            return Err("Local wizard has no visible positive health".into());
        }
        Ok(health)
    }

    pub(super) fn actor(&self, read: &Read, input: &Value) -> Result<usize> {
        let binding = &self.binding;
        let frame = binding
            .frame
            .as_ref()
            .ok_or("Visual planning hand is unconfirmed")?;
        let ctx = &frame.context;
        let prompt = binding
            .selection_prompt
            .as_ref()
            .ok_or("Planning selection prompt is unconfirmed")?;
        let fields = &read.combat_context.field_candidates;
        let ticks = read.observed_utc_ticks;
        if binding.state != "bound"
            || !frame.planning
            || frame.card_selected
            || ctx.wizard_id.is_empty()
            || frame.actor_subject_id != ctx.wizard_id
            || ctx.encounter_id != read.duel().id
            || ctx.round != Some(read.duel().round)
            || frame.source_utc_ticks != ticks
            || prompt.mode != "select-discard"
            || prompt.wizard != ctx.wizard_id
            || prompt.duel != ctx.encounter_id
            || prompt.round != ctx.round
            || prompt.tree_utc_ticks == 0
            || prompt.frame_utc_ticks == 0
            || prompt.tree_utc_ticks > ticks
            || ticks - prompt.tree_utc_ticks > 1_500_000
            || ticks.abs_diff(prompt.frame_utc_ticks) > 1_500_000
            || prompt.tree_utc_ticks.abs_diff(prompt.frame_utc_ticks) > 1_500_000
        {
            return Err("Party binding does not match this planning observation".into());
        }
        let no_rejections = input
            .pointer("/CombatContext/FieldCandidates/Rejected")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty);
        let subjects: BTreeSet<_> = binding.cards.iter().map(|card| &card.subject_id).collect();
        if !no_rejections
            || fields.selected_card.is_some()
            || fields.cards.is_empty()
            || fields.cards.len() > 16
            || binding.cards.len() != fields.cards.len()
            || subjects.len() != fields.cards.len()
            || fields.cards.iter().any(|card| {
                let id = format!("spell:{}", card.spell_id);
                card.spell_id == 0
                    || card.checked_candidate != Some(false)
                    || !binding.cards.iter().any(|bound| {
                        bound.subject_id == id
                            && bound.template_name == card.template_name
                            && bound.enabled == observed_control(&read.combat_context, card)
                    })
            })
        {
            return Err(
                "Visible card instances or eligibility disagree with the saved hand".into(),
            );
        }

        let health = self.local_health(frame)?;
        let roster = &fields.participants;
        // The shared reader stores duel membership as a set, which collapses repeated IDs.
        let member_count = input
            .pointer("/CombatContext/DuelCandidates/ParticipantOwnerIds")
            .and_then(Value::as_array)
            .map(Vec::len);
        if member_count != Some(read.duel().participant_owner_ids.len()) {
            return Err("Duel member owner IDs must be unique".into());
        }
        if let Some(identities) = &fields.participant_identities {
            if roster.len() > 8 || identities.len() > roster.len() {
                return Err("Participant identity count exceeds the party roster".into());
            }
            let mut indices = BTreeSet::new();
            let mut owners = BTreeSet::new();
            for id in identities {
                let mut rows = roster
                    .iter()
                    .filter(|p| p.control_index == Some(id.control_index));
                let mut controls = read
                    .combat_context
                    .controls
                    .iter()
                    .filter(|c| c.index == id.control_index);
                if !indices.insert(id.control_index)
                    || !owners.insert(&id.owner_id)
                    || id.runtime_type != "ClientCombatParticipant"
                    || !matches!(rows.next(), Some(p) if p.owner_id == id.owner_id)
                    || rows.next().is_some()
                    || !matches!(controls.next(), Some(c) if c.visible == Some(true) && c.kind.as_deref() == Some("combatant-container"))
                    || controls.next().is_some()
                {
                    return Err(
                        "Participant identity disagrees with the visible roster controls".into(),
                    );
                }
            }
        }
        let mut matches = roster
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_player && p.visible_health() == Some(health));
        let (index, actor) = matches.next().ok_or("Local health matched no player")?;
        if matches.next().is_some()
            || actor.owner_id != ctx.wizard_id
            || roster
                .iter()
                .filter(|p| p.is_player)
                .any(|p| p.visible_health().is_none())
        {
            return Err("Local health does not uniquely identify the reviewed wizard".into());
        }
        let allies = roster.iter().filter(|p| p.team_id == actor.team_id).count();
        let foes = roster.len() - allies;
        let teams: BTreeSet<_> = roster.iter().map(|p| p.team_id).collect();
        if !(2..=4).contains(&allies)
            || !(1..=4).contains(&foes)
            || teams.len() != 2
            || roster
                .iter()
                .any(|p| p.owner_id.is_empty() || p.is_player != (p.team_id == actor.team_id))
        {
            return Err("Party review requires allied wizards and opposing PvE enemies".into());
        }
        Ok(index)
    }
}

pub(super) fn has_control_identity(read: &Read, p: &super::Participant) -> bool {
    read.combat_context
        .field_candidates
        .participant_identities
        .iter()
        .flatten()
        .any(|id| Some(id.control_index) == p.control_index && id.owner_id == p.owner_id)
}

/// Conditional single-recipient branches. A control identity corroborates the stat
/// row for that wizard; the actual target and amount healed remain unobserved.
pub(super) fn friendly_heal_options(read: &Read, base_heal: u32) -> Value {
    let actor = read.player();
    let fields = &read.combat_context.field_candidates;
    let mut allies: Vec<_> = fields
        .participants
        .iter()
        .filter(|p| p.is_player && p.team_id == actor.team_id)
        .collect();
    allies.sort_by(|a, b| a.owner_id.cmp(&b.owner_id));
    let recipients: Vec<_> = allies
        .into_iter()
        .map(|p| {
            let identified = has_control_identity(read, p);
            let (status, projection) = match (identified, p.visible_health(), p.max_health) {
                (false, _, _) => ("participant-control-unconfirmed", None),
                (true, Some(0), _) => ("revival-unmodeled", None),
                (true, Some(hp), Some(max)) if hp <= max && max > 0 => {
                    let gain = base_heal.min(max - hp);
                    (
                        "conditional",
                        Some(json!({
                            "healthBefore": hp, "maxHealth": max, "baseHpRestored": gain,
                            "baseHealthAfterHeal": hp + gain
                        })),
                    )
                }
                _ => ("health-range-unknown", None),
            };
            json!({"subjectId":p.owner_id, "isCaster":p.owner_id == actor.owner_id,
            "status":status, "projection":projection})
        })
        .collect();
    json!({"targetMode":"one-friendly", "baseHeal":base_heal, "recipients":recipients})
}

fn load<T: DeserializeOwned>(path: &Path, limit: u64) -> Result<T> {
    let mut data = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err("Party replay evidence exceeded size limit".into());
    }
    Ok(serde_json::from_slice(&data)?)
}

pub(super) fn run(hand: &Path, binding: &Path, globe: &Path) -> Result<()> {
    let input = load(hand, 8 * 1024 * 1024)?;
    let evidence = Evidence {
        binding: load(binding, 256 * 1024)?,
        globe: load(globe, 64 * 1024)?,
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report(&input, &evidence))?
    );
    Ok(())
}

fn report(input: &Value, evidence: &Evidence) -> Value {
    let read = match parse_with_review(input, Some(evidence)) {
        Ok(read) => read,
        Err(reason) => {
            return json!({"support": "waiting", "reason": reason.to_string(),
            "dispatchAuthorized": false, "proposal": null})
        }
    };
    let mut result = forecast(&read);
    if read.duel().observed_round.is_none() {
        result["basis"]["roundSource"] = json!("saved-hand-binding");
        result["basis"]["observedDuelRound"] = Value::Null;
    }
    result["partyReview"] = json!({
        "frameSha256": evidence.globe.frame_sha256,
        "localHealth": read.player().visible_health(),
        "actorSubjectId": read.player().owner_id,
        "unmodeled": ["ally actions", "ally healing versus an attack or defensive cast", "enemy next action"]
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse, tests::planning_read};

    fn fixture() -> (Value, Value, Value) {
        let mut raw = planning_read(json!(true));
        let ctx = &mut raw["CombatContext"];
        let mut ally = ctx["FieldCandidates"]["Participants"][0].clone();
        ally["OwnerId"] = json!("ally");
        ally["Health"] = json!(73);
        ctx["FieldCandidates"]["Participants"]
            .as_array_mut()
            .unwrap()
            .insert(0, ally);
        ctx["FieldCandidates"]["Rejected"] = json!([]);
        ctx["DuelCandidates"]["ParticipantOwnerIds"] = json!(["ally", "wizard", "enemy"]);
        let digest = "ab".repeat(32);
        let binding = json!({
            "state":"bound","frame":{"frame_sha256":digest,"context":{"wizard_id":"wizard","encounter_id":"duel","round":1},
                "source_utc_ticks":1,"actor_subject_id":"wizard","client_width":2544,"client_height":1372,
                "planning":true,"card_selected":false},
            "cards":[{"subject_id":"spell:42","template_name":"Hit","enabled":true}],
            "selection_prompt":{"mode":"select-discard","wizard":"wizard","duel":"duel","round":1,"tree_utc_ticks":1,"frame_utc_ticks":2}
        });
        let globe = json!({"frameSha256": digest.to_uppercase(), "detector":"windows-ocr-exact-text",
            "geometry":{"Width":2544,"Height":1372},"Status":"found",
            "Matches":[{"Text":"100","Normalized":{"X":0.01,"Y":0.90,"W":0.03,"H":0.02}}]});
        (raw, binding, globe)
    }

    fn review(raw: &Value, binding: &Value, globe: &Value) -> Result<Value> {
        let evidence = Evidence {
            binding: serde_json::from_value(binding.clone())?,
            globe: serde_json::from_value(globe.clone())?,
        };
        Ok(forecast(&parse_with_review(raw, Some(&evidence))?))
    }

    #[test]
    fn missing_duel_round_can_use_the_same_saved_hand_but_never_overrides_a_conflict() {
        let (mut raw, mut binding, globe) = fixture();
        binding["frame"]["context"]["snapshot_id"] = json!("ab".repeat(32));
        binding["frame"]["context"]["observed_ms"] = json!(0);
        binding["hand"] = json!({"context":binding["frame"]["context"],
            "instances":[{"subject_id":"spell:42","enabled":true}]});
        let evaluate = |raw: &Value, bind: &Value| {
            report(
                raw,
                &Evidence {
                    binding: serde_json::from_value(bind.clone()).unwrap(),
                    globe: serde_json::from_value(globe.clone()).unwrap(),
                },
            )
        };
        let numbered = evaluate(&raw, &binding);
        assert!(numbered["proposal"].is_object());
        assert!(numbered["basis"].get("roundSource").is_none());
        let numbered_read = raw.clone();
        raw["CombatContext"]["DuelCandidates"]
            .as_object_mut()
            .unwrap()
            .remove("Round");
        for absent in [true, false] {
            if !absent {
                raw["CombatContext"]["DuelCandidates"]["Round"] = Value::Null;
            }
            let recovered = evaluate(&raw, &binding);
            assert_eq!(recovered["proposal"], numbered["proposal"]);
            assert_eq!(recovered["basis"]["round"], 1);
            assert_eq!(recovered["basis"]["roundSource"], "saved-hand-binding");
            assert_eq!(
                recovered["basis"].get("observedDuelRound"),
                Some(&Value::Null)
            );
            assert_eq!(recovered["dispatchAuthorized"], false);
            assert!(parse(&raw).is_err());
        }
        for (path, value) in [
            ("/hand", Value::Null),
            ("/hand/context/round", json!(2)),
            ("/hand/context/encounter_id", json!("other-duel")),
            ("/hand/context/snapshot_id", json!("cd".repeat(32))),
            ("/hand/context/observed_ms", json!(1)),
            ("/hand/context/wizard_id", json!("ally")),
            ("/hand/instances/0/enabled", json!(false)),
            ("/hand/instances/0/subject_id", json!("spell:24")),
            ("/hand/instances", json!([])),
            ("/selection_prompt/round", Value::Null),
            ("/selection_prompt/round", json!(2)),
            ("/frame/context/round", Value::Null),
            ("/frame/source_utc_ticks", json!(2)),
        ] {
            let mut other = binding.clone();
            *other.pointer_mut(path).unwrap() = value;
            let result = evaluate(&raw, &other);
            assert_eq!(result["support"], "waiting", "{path}");
            assert!(result["proposal"].is_null());
            let direct = evaluate(&numbered_read, &other);
            if path == "/hand" {
                assert_eq!(direct, numbered, "legacy binding without the optional hand");
            } else {
                assert_eq!(direct["support"], "waiting", "numbered duel at {path}");
                assert!(direct["proposal"].is_null());
            }
        }
        let mut equivalent = binding.clone();
        equivalent["hand"]["context"]["snapshot_id"] = json!("AB".repeat(32));
        assert_eq!(evaluate(&numbered_read, &equivalent), numbered);
        assert_eq!(
            evaluate(&raw, &equivalent)["proposal"],
            numbered["proposal"]
        );
        for invalid in [json!(0), json!(2), json!(-1), json!("1")] {
            raw["CombatContext"]["DuelCandidates"]["Round"] = invalid;
            assert_eq!(evaluate(&raw, &binding)["support"], "waiting");
        }
    }

    fn healing_hand() -> (Value, Value, Value) {
        let (mut raw, mut binding, globe) = fixture();
        let ctx = &mut raw["CombatContext"];
        let mut identities = Vec::new();
        for (row, owner) in ["ally", "wizard", "enemy"].iter().enumerate() {
            let index = 10 + row;
            ctx["FieldCandidates"]["Participants"][row]["ControlIndex"] = json!(index);
            identities.push(json!({"ControlIndex":index, "OwnerId":owner,
                "RuntimeType":"ClientCombatParticipant"}));
            ctx["Controls"].as_array_mut().unwrap().push(json!({
                "Index":index, "Kind":"combatant-container", "Visible":true
            }));
        }
        let fields = &mut ctx["FieldCandidates"];
        fields["ParticipantIdentities"] = json!(identities);
        fields["Cards"][0]["TemplateName"] = json!("Mend");
        fields["Cards"][0]["Effects"] = json!([{
            "EffectType":3, "Target":9, "SchoolId":2343174, "Parameter":40, "Rounds":0
        }]);
        binding["cards"][0]["template_name"] = json!("Mend");
        (raw, binding, globe)
    }

    #[test]
    fn friendly_heal_is_capped_per_identified_wizard_and_survives_roster_reordering() {
        let (mut raw, binding, globe) = healing_hand();
        for _ in 0..3 {
            let result = review(&raw, &binding, &globe).unwrap();
            let options = &result["candidates"][0]["friendlyHealOptions"];
            let recipients = options["recipients"].as_array().unwrap();
            assert_eq!(options["baseHeal"], 40);
            assert_eq!(recipients.len(), 2);
            assert_eq!(recipients[0]["subjectId"], "ally");
            assert_eq!(recipients[0]["projection"]["baseHpRestored"], 27);
            assert_eq!(recipients[0]["projection"]["baseHealthAfterHeal"], 100);
            assert_eq!(recipients[1]["subjectId"], "wizard");
            assert_eq!(recipients[1]["projection"]["baseHpRestored"], 0);
            assert_eq!(
                result["proposal"]["target"],
                json!({"kind":"ally","subject":"ally"})
            );
            assert_eq!(result["dispatchAuthorized"], false);
            raw["CombatContext"]["FieldCandidates"]["Participants"]
                .as_array_mut()
                .unwrap()
                .rotate_left(1);
        }
    }

    #[test]
    fn ally_estimates_require_a_castable_single_friendly_heal() {
        let (raw, binding, globe) = healing_hand();
        for unsupported_target in [6, 7, 11, 16] {
            let mut altered = raw.clone();
            altered["CombatContext"]["FieldCandidates"]["Cards"][0]["Effects"][0]["Target"] =
                json!(unsupported_target);
            let result = review(&altered, &binding, &globe).unwrap();
            assert!(result["candidates"][0].get("friendlyHealOptions").is_none());
        }
        let mut grayed = raw;
        let card = &mut grayed["CombatContext"]["FieldCandidates"]["Cards"][0];
        card["GrayedCandidate"] = json!(true);
        card["CastableCandidate"] = json!(false);
        let mut disabled = binding;
        disabled["cards"][0]["enabled"] = json!(false);
        let result = review(&grayed, &disabled, &globe).unwrap();
        assert!(result["candidates"][0].get("friendlyHealOptions").is_none());
    }

    #[test]
    fn friendly_heal_distinguishes_unknown_recipient_from_contradictory_evidence() {
        let (raw, binding, globe) = healing_hand();
        for (field, value, expected) in [
            ("Health", json!(0), "revival-unmodeled"),
            ("MaxHealth", Value::Null, "health-range-unknown"),
            ("MaxHealth", json!(60), "health-range-unknown"),
        ] {
            let mut altered = raw.clone();
            altered["CombatContext"]["FieldCandidates"]["Participants"][0][field] = value;
            let result = review(&altered, &binding, &globe).unwrap();
            let ally = &result["candidates"][0]["friendlyHealOptions"]["recipients"][0];
            assert_eq!(ally["status"], expected);
            assert!(ally["projection"].is_null());
        }
        let mut partial = raw.clone();
        partial["CombatContext"]["FieldCandidates"]["ParticipantIdentities"]
            .as_array_mut()
            .unwrap()
            .remove(0);
        let result = review(&partial, &binding, &globe).unwrap();
        let recipients = &result["candidates"][0]["friendlyHealOptions"]["recipients"];
        assert_eq!(recipients[0]["status"], "participant-control-unconfirmed");
        assert!(recipients[0]["projection"].is_null());
        assert_eq!(recipients[1]["status"], "conditional");
        assert!(result["proposal"].is_null());
        for (path, value) in [
            (
                "/CombatContext/FieldCandidates/ParticipantIdentities/0/OwnerId",
                json!("wizard"),
            ),
            (
                "/CombatContext/FieldCandidates/ParticipantIdentities/1/ControlIndex",
                json!(10),
            ),
            ("/CombatContext/Controls/1/Visible", json!(false)),
            ("/CombatContext/Controls/1/Kind", json!("card")),
        ] {
            let mut altered = raw.clone();
            *altered.pointer_mut(path).unwrap() = value;
            assert!(review(&altered, &binding, &globe).is_err(), "{path}");
        }
    }

    #[test]
    fn review_resolves_local_wizard_and_enemy_independently_of_roster_order() {
        let (mut raw, binding, globe) = fixture();
        assert!(parse(&raw).is_err());
        for _ in 0..3 {
            let receipt = review(&raw, &binding, &globe).unwrap();
            assert_eq!(receipt["support"], "party-replay-advisory");
            assert_eq!(receipt["dispatchAuthorized"], false);
            assert_eq!(receipt["basis"]["wizard"], "wizard");
            assert_eq!(receipt["proposal"]["target"]["subject"], "enemy");
            raw["CombatContext"]["FieldCandidates"]["Participants"]
                .as_array_mut()
                .unwrap()
                .rotate_left(1);
        }
    }

    #[test]
    fn repeated_duel_member_withholds_party_advice() {
        let (mut raw, binding, globe) = fixture();
        let evidence = Evidence {
            binding: serde_json::from_value(binding).unwrap(),
            globe: serde_json::from_value(globe).unwrap(),
        };
        assert_eq!(report(&raw, &evidence)["support"], "party-replay-advisory");
        raw["CombatContext"]["DuelCandidates"]["ParticipantOwnerIds"]
            .as_array_mut()
            .unwrap()
            .push(json!("ally"));
        let result = report(&raw, &evidence);
        assert_eq!(result["support"], "waiting");
        assert_eq!(result["reason"], "Duel member owner IDs must be unique");
        assert!(result["proposal"].is_null());
        assert_eq!(result["dispatchAuthorized"], false);
    }

    #[test]
    fn replay_withholds_ambiguous_health_incomplete_party_and_card_disagreement() {
        let (raw, binding, globe) = fixture();
        for (path, value) in [
            (
                "/CombatContext/FieldCandidates/Participants/0/Health",
                json!(100),
            ),
            (
                "/CombatContext/FieldCandidates/Participants/0/HealthHidden",
                json!(true),
            ),
            (
                "/CombatContext/FieldCandidates/Participants/2/IsPlayer",
                json!(true),
            ),
            (
                "/CombatContext/FieldCandidates/Participants/0/TeamId",
                json!(2),
            ),
            (
                "/CombatContext/DuelCandidates/ParticipantOwnerIds",
                json!(["wizard", "enemy"]),
            ),
            (
                "/CombatContext/FieldCandidates/Rejected",
                json!([{"Kind":"participant"}]),
            ),
            ("/CombatContext/FieldCandidates/Cards/0/SpellId", json!(41)),
            (
                "/CombatContext/FieldCandidates/Cards/0/CastableCandidate",
                json!(false),
            ),
            (
                "/CombatContext/FieldCandidates/Cards/0/CheckedCandidate",
                Value::Null,
            ),
        ] {
            let mut changed = raw.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(review(&changed, &binding, &globe).is_err(), "{path}");
        }
    }

    #[test]
    fn replay_rejects_foreign_frames_stale_prompts_and_text_outside_the_globe() {
        let (raw, binding, globe) = fixture();
        for (path, value) in [
            ("/frame/source_utc_ticks", json!(2)),
            ("/frame/context/encounter_id", json!("other")),
            ("/frame/context/round", json!(2)),
            ("/selection_prompt/frame_utc_ticks", json!(1_500_002)),
            ("/selection_prompt/wizard", json!("ally")),
            ("/frame/card_selected", json!(true)),
        ] {
            let mut changed = binding.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(review(&raw, &changed, &globe).is_err(), "{path}");
        }
        for (path, value) in [
            ("/frameSha256", json!("cd".repeat(32))),
            ("/Status", json!("ambiguous")),
            ("/geometry/Width", json!(1280)),
            ("/Matches/0/Normalized/X", json!(0.5)),
            ("/Matches/0/Text", json!("73")),
            ("/Matches", json!([])),
        ] {
            let mut changed = globe.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(review(&raw, &binding, &changed).is_err(), "{path}");
        }
    }

    #[test]
    fn missing_visual_hand_or_prompt_yields_a_wait_with_a_reason() {
        let (raw, binding, globe) = fixture();
        for (path, reason) in [
            ("frame", "Visual planning hand is unconfirmed"),
            (
                "selection_prompt",
                "Planning selection prompt is unconfirmed",
            ),
        ] {
            let mut changed = binding.clone();
            changed[path] = Value::Null;
            let evidence = Evidence {
                binding: serde_json::from_value(changed).unwrap(),
                globe: serde_json::from_value(globe.clone()).unwrap(),
            };
            let result = report(&raw, &evidence);
            assert_eq!(result["support"], "waiting");
            assert_eq!(result["reason"], reason);
            assert!(result["proposal"].is_null());
            assert_eq!(result["dispatchAuthorized"], false);
        }
    }
}
