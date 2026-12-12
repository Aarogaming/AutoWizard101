//! Offline join of an engine's combat decision with a saved reader observation.
//!
//! The observation is the independent witness: the verdict says whether the card the engine chose
//! is in the hand the reader saw, under that name and castable. Anything absent or ambiguous fails
//! its check. It only reads two files and grants no live action authority.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "fallback.combat.decision-check",
        inputs: &["engine-decision", "saved-observation"],
        outputs: &["verdict"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::fs;
use std::io::Read;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

/// Largest observation or decision read.
const MAX_JSON_BYTES: u64 = 1_000_000;

/// The card an engine chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Decision {
    /// Hand position, from zero.
    pub slot: u64,
    /// Spell name, trimmed.
    pub name: String,
}

/// One join check.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    /// Stable check name.
    pub check: &'static str,
    /// Whether it passed.
    pub ok: bool,
    /// What was compared.
    pub detail: String,
}

/// The verdict on one decision.
#[derive(Debug, Clone, Serialize)]
pub struct Verdict {
    /// True only when every check passed.
    pub ok: bool,
    /// Checks in evaluation order.
    pub checks: Vec<Check>,
    /// The decision as understood; absent when the observation could not be read at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
}

/// Accepts `{slot_index, spell_name}` or the `{PrimaryCard: {HandIndex, Name}}` shape.
pub fn normalize_decision(raw: &Value) -> Result<Decision, String> {
    let object = raw.as_object().ok_or("decision must be a JSON object")?;
    let (slot, name) = if object.contains_key("slot_index") {
        (object.get("slot_index"), object.get("spell_name"))
    } else if let Some(card) = object.get("PrimaryCard") {
        (card.get("HandIndex"), card.get("Name"))
    } else {
        return Err("decision needs slot_index/spell_name or PrimaryCard".into());
    };
    let slot = slot
        .and_then(Value::as_u64)
        .ok_or("decision slot must be a non-negative integer")?;
    let name = name
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or("decision spell name is missing")?;
    Ok(Decision {
        slot,
        name: name.to_string(),
    })
}

/// Letters and digits only, without case, so punctuation and spacing do not separate names.
fn folded(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// Whether a reader field says anything: not missing, null, false, zero or empty.
fn present(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(members) => !members.is_empty(),
    }
}

/// Text as itself, anything else as JSON.
fn shown(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_string)
}

/// Runs the join checks. Content defects fail checks rather than returning an error.
pub fn verify(observation: &Value, decision: &Decision) -> Verdict {
    let check = |check: &'static str, ok: bool, detail: String| Check { check, ok, detail };
    if !observation.is_object() {
        return Verdict {
            ok: false,
            checks: vec![check(
                "observation_object",
                false,
                "observation must be a JSON object".into(),
            )],
            decision: None,
        };
    }
    let cards = observation["cards"].as_array();
    let qualification = &observation["qualification"];
    let mut checks = vec![
        check(
            "observation_has_cards",
            cards.is_some_and(|cards| !cards.is_empty()),
            format!(
                "cards={}",
                cards.map_or(-1, |cards| i64::try_from(cards.len()).unwrap_or(i64::MAX))
            ),
        ),
        check(
            "qualification_present",
            present(qualification),
            shown(qualification),
        ),
    ];

    let slot = decision.slot;
    let at_slot: Vec<&Value> = cards
        .into_iter()
        .flatten()
        .filter(|card| card["controlIndex"].as_u64() == Some(slot))
        .collect();
    // Two cards claiming one slot witness neither.
    let (chosen, seen) = match at_slot.as_slice() {
        [card] => (Some(*card), "observed"),
        [] => (None, "not in observed hand"),
        _ => (None, "observed more than once"),
    };
    checks.push(check(
        "slot_observed",
        chosen.is_some(),
        format!("slot {slot} {seen}"),
    ));
    match chosen {
        Some(card) => {
            let observed = card["templateName"].as_str().unwrap_or("");
            checks.push(check(
                "name_match",
                folded(observed) == folded(&decision.name) && !folded(observed).is_empty(),
                format!(
                    "decision={} observed={}",
                    decision.name,
                    if observed.is_empty() {
                        "(empty)"
                    } else {
                        observed
                    }
                ),
            ));
            let castable = &card["castableCandidate"];
            checks.push(check(
                "castable",
                *castable == Value::Bool(true),
                format!("castableCandidate={castable}"),
            ));
        }
        None => {
            let card = if at_slot.is_empty() {
                "card"
            } else {
                "single card"
            };
            for name in ["name_match", "castable"] {
                checks.push(check(name, false, format!("no {card} at slot {slot}")));
            }
        }
    }
    Verdict {
        ok: checks.iter().all(|check| check.ok),
        checks,
        decision: Some(decision.clone()),
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let at = |why: String| format!("{}: {why}", path.display());
    let mut raw = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_JSON_BYTES + 1).read_to_end(&mut raw))
        .map_err(|e| at(e.to_string()))?;
    if raw.len() as u64 > MAX_JSON_BYTES {
        return Err(at("exceeds the size limit".into()));
    }
    serde_json::from_slice(&raw).map_err(|e| at(e.to_string()))
}

/// Parses `--observation <json> --decision <json>` and returns the verdict; `Err` is bad input.
pub fn run(args: &[String]) -> Result<Verdict, String> {
    const USAGE: &str = "usage: maelstrom-combat-decision --observation <json> --decision <json>";
    let (mut observation, mut decision) = (None, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let target = match arg.as_str() {
            "--observation" => &mut observation,
            "--decision" => &mut decision,
            other => return Err(format!("unexpected argument '{other}'\n{USAGE}")),
        };
        let value = rest.next().ok_or(USAGE)?;
        if target.replace(value).is_some() {
            return Err(format!("{arg} given twice\n{USAGE}"));
        }
    }
    let (Some(observation), Some(decision)) = (observation, decision) else {
        return Err(USAGE.into());
    };
    let observation = read_json(Path::new(observation))?;
    let decision = normalize_decision(&read_json(Path::new(decision))?)?;
    Ok(verify(&observation, &decision))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hand(cards: Value) -> Value {
        json!({"qualification": "source-layout-only", "cards": cards})
    }

    fn card(index: u64, name: &str, castable: bool) -> Value {
        json!({"controlIndex": index, "templateName": name, "castableCandidate": castable})
    }

    fn chose(slot: u64, name: &str) -> Decision {
        normalize_decision(&json!({"slot_index": slot, "spell_name": name})).expect("decision")
    }

    fn failed(verdict: &Verdict) -> Vec<&'static str> {
        assert_eq!(verdict.ok, verdict.checks.iter().all(|c| c.ok));
        verdict
            .checks
            .iter()
            .filter(|c| !c.ok)
            .map(|c| c.check)
            .collect()
    }

    #[test]
    fn both_engine_shapes_are_read_and_others_refused() {
        let flat = normalize_decision(&json!({"slot_index": 1, "spell_name": " Firecat "}));
        let nested =
            normalize_decision(&json!({"PrimaryCard": {"Name": "Firecat", "HandIndex": 1}}));
        assert_eq!(flat.expect("flat"), nested.expect("nested"));
        for bad in [
            json!("not-a-dict"),
            json!({"foo": 1}),
            json!({"slot_index": -1, "spell_name": "Firecat"}),
            json!({"slot_index": 1.0, "spell_name": "Firecat"}),
            json!({"slot_index": true, "spell_name": "Firecat"}),
            json!({"slot_index": 0, "spell_name": "  "}),
            json!({"PrimaryCard": null}),
        ] {
            assert!(normalize_decision(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_matching_decision_passes_every_check_in_order() {
        let verdict = verify(
            &hand(json!([
                card(0, "Fire Cat", true),
                card(1, "Fire Elf", true)
            ])),
            &chose(0, "firecat"),
        );
        assert!(verdict.ok, "{verdict:?}");
        let names: Vec<_> = verdict.checks.iter().map(|c| c.check).collect();
        assert_eq!(
            names,
            [
                "observation_has_cards",
                "qualification_present",
                "slot_observed",
                "name_match",
                "castable"
            ]
        );
    }

    #[test]
    fn each_defect_fails_its_own_check() {
        let one = hand(json!([card(0, "Firecat", true)]));
        assert_eq!(failed(&verify(&one, &chose(0, "Scorpion"))), ["name_match"]);
        assert_eq!(
            failed(&verify(&one, &chose(5, "Firecat"))),
            ["slot_observed", "name_match", "castable"]
        );
        assert_eq!(
            failed(&verify(
                &hand(json!([card(0, "Firecat", false)])),
                &chose(0, "Firecat")
            )),
            ["castable"]
        );
        assert_eq!(
            failed(&verify(
                &json!({"cards": [card(0, "Firecat", true)]}),
                &chose(0, "Firecat")
            )),
            ["qualification_present"]
        );
        assert!(!verify(&hand(json!([])), &chose(0, "Firecat")).ok);
        assert_eq!(
            failed(&verify(&json!([]), &chose(0, "Firecat"))),
            ["observation_object"]
        );
    }

    #[test]
    fn ambiguous_or_unreadable_cards_witness_nothing() {
        let twice = hand(json!([card(0, "Scorpion", true), card(0, "Firecat", true)]));
        assert!(failed(&verify(&twice, &chose(0, "Firecat"))).contains(&"slot_observed"));
        // A name of only punctuation folds to nothing and must not match another such name.
        let blank = hand(json!([card(0, "??", true)]));
        assert_eq!(failed(&verify(&blank, &chose(0, "!!"))), ["name_match"]);
        let loose = hand(json!([{"controlIndex": false, "templateName": "Firecat"}, 7]));
        assert!(failed(&verify(&loose, &chose(0, "Firecat"))).contains(&"slot_observed"));
    }

    #[test]
    fn arguments_must_name_both_files_once() {
        for args in [vec![], vec!["--observation"], vec!["--decision", "d.json"]] {
            let args: Vec<String> = args.into_iter().map(String::from).collect();
            assert!(run(&args).is_err(), "{args:?}");
        }
        let twice = ["--observation", "a", "--observation", "b"].map(String::from);
        assert!(run(&twice).is_err_and(|e| e.contains("twice")));
    }
}
