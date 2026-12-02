//! Differential parity: Rust `skeleton_autofill` against the Python oracle
//! (`tools/skeleton_autofill.py`, removed 2026-12-02) on a seeded corpus (PROP-AUTOFILL-RUST-01).
//!
//! `fixtures/autofill-python-oracle.jsonl` is a frozen recording: the Python tool and its
//! generator `tools/make_autofill_parity_corpus.py` were removed after this test passed (both are
//! in commit `3b30bd19`). It holds 100 seeded synthetic traces (keys, mouse,
//! intents, prompts, poses, entities, sensors, deck IDs and a few schema violations), each with
//! the `min_occurrences` used, whether `KNOWLEDGE` was supplied, and the Python output or error.
//! The test runs the Rust builder on the same input and compares the whole patch as JSON.
//!
//! Measured 2026-12-02: after the two deliberate differences in `canonicalize_python`, Rust and
//! Python agree on every field of every accepted trace and reject the same traces (also checked
//! on a 300-case corpus before committing this smaller one).

use maelstrom_core::adapter_manifest::normalize_input_token;
use maelstrom_core::skeleton_autofill::build_autofill_patch_from_json;
use maelstrom_core::virtual_patch::sha256_hex;
use serde_json::Value;

/// Applies the two deliberate Rust changes to a Python patch so the rest can be compared:
/// 1. key tokens are canonicalized with `normalize_input_token` (`q` -> `Q`, `Shift` -> `LSHIFT`),
///    which also changes the binding sort order;
/// 2. deck IDs use the first 8 hex of SHA-256 instead of SHA-1 over the `|`-joined actions.
fn canonicalize_python(mut patch: Value) -> Value {
    if let Some(bindings) = patch["candidates"]["bindings"].as_array_mut() {
        for b in bindings.iter_mut() {
            if b["inputKind"] == "key" {
                let tok = b["inputToken"].as_str().unwrap_or_default().to_owned();
                if let Some(canon) = normalize_input_token("key", &tok) {
                    b["inputToken"] = Value::from(canon);
                }
            }
        }
        let key = |b: &Value| {
            (
                b["semanticAction"].as_str().unwrap_or_default().to_owned(),
                b["inputKind"].as_str().unwrap_or_default().to_owned(),
                b["inputToken"].as_str().unwrap_or_default().to_owned(),
            )
        };
        bindings.sort_by_key(key);
    }
    if let Some(decks) = patch["candidates"]["decks"].as_array_mut() {
        for d in decks.iter_mut() {
            let labels: Vec<String> = d["entries"]
                .as_array()
                .map(|e| {
                    e.iter()
                        .map(|x| x["label"].as_str().unwrap_or_default().to_owned())
                        .collect()
                })
                .unwrap_or_default();
            let digest = sha256_hex(labels.join("|").as_bytes())[..8].to_owned();
            d["deckId"] = Value::from(format!("deck.auto.{digest}"));
            if let Some(entries) = d["entries"].as_array_mut() {
                for (i, e) in entries.iter_mut().enumerate() {
                    e["entryId"] = Value::from(format!("{digest}.{}", i + 1));
                }
            }
        }
    }
    patch
}

const CORPUS: &str = include_str!("fixtures/autofill-python-oracle.jsonl");

/// Knowledge snapshot the recorded cases with `withKnowledge` were generated with.
const KNOWLEDGE: &str = r#"{"entities":[{"entityId":"mc.creeper","displayName":"Creeper","kind":"enemy"},{"entityId":"mc.pig","displayName":"Pig","kind":"passive"},{"entityId":"mc.zombie","displayName":"Zombie","kind":"enemy"}],"relationships":[{"subjectEntityId":"mc.creeper","typeId":"effective_against","objectEntityId":"tool.diamond_sword"},{"subjectEntityId":"mc.creeper","typeId":"drops","objectEntityId":"item.gunpowder"},{"subjectEntityId":"mc.zombie","typeId":"drops","objectEntityId":"item.flesh"}]}"#;

fn diff(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                let p = format!("{path}.{k}");
                match (x.get(k), y.get(k)) {
                    (Some(u), Some(v)) => diff(&p, u, v, out),
                    (u, v) => out.push(format!("{p}: rust {u:?} python {v:?}")),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (u, v)) in x.iter().zip(y).enumerate() {
                diff(&format!("{path}[{i}]"), u, v, out);
            }
        }
        (Value::Number(x), Value::Number(y)) if x.as_f64() == y.as_f64() => {}
        _ if a == b => {}
        _ => out.push(format!("{path}: rust {a} python {b}")),
    }
}

#[test]
fn rust_autofill_matches_python_oracle_on_seeded_corpus() {
    let (mut cases, mut errors_both) = (0usize, 0usize);
    let mut mismatches: Vec<String> = Vec::new();
    for line in CORPUS.lines().filter(|l| !l.trim().is_empty()) {
        let case: Value = serde_json::from_str(line).expect("corpus line");
        cases += 1;
        let trace = case["trace"].to_string();
        let knowledge = case["withKnowledge"]
            .as_bool()
            .expect("withKnowledge")
            .then_some(KNOWLEDGE);
        let min = case["minOccurrences"].as_u64().expect("minOccurrences") as usize;
        let python = &case["python"];
        let rust = build_autofill_patch_from_json(&trace, knowledge, None, min);
        let session = case["trace"]["session"].as_str().unwrap_or("?").to_owned();
        match (rust, python.get("error")) {
            (Err(_), Some(_)) => errors_both += 1,
            (Err(e), None) => mismatches.push(format!("{session}: rust error {e:?}, python ok")),
            (Ok(_), Some(e)) => mismatches.push(format!("{session}: rust ok, python error {e}")),
            (Ok(patch), None) => {
                let r = serde_json::to_value(&patch).expect("serialize patch");
                let mut d = Vec::new();
                diff("", &r, &canonicalize_python(python.clone()), &mut d);
                mismatches.extend(d.into_iter().map(|m| format!("{session}: {m}")));
            }
        }
    }
    println!(
        "{cases} cases, {errors_both} rejected by both, {} mismatches",
        mismatches.len()
    );
    for m in mismatches.iter().take(40) {
        println!("  {m}");
    }
    assert_eq!(cases, 100);
    assert!(errors_both > 0, "corpus exercises rejection paths");
    assert!(mismatches.is_empty(), "{} mismatches", mismatches.len());
}
