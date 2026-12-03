//! Differential parity test: pure-Rust [`maelstrom_core::hypothesis_ledger::HypothesisLedger`]
//! vs the Python reference oracle (`tools/w101_hypothesis_ledger.py`) for
//! `PROP-W101-BUILD-REALIGN-01` Slice S2.
//!
//! Runs the exact same sequence of diff findings, adversarial transitions, reopenings,
//! promotion-blocker queries, and tampered-JSON rejections through both implementations and
//! asserts identical JSON text and blocker parity.

use std::path::Path;
use std::process::Command;

use maelstrom_core::hypothesis_ledger::{DiffFindingInput, HypothesisLedger};
use serde_json::Value;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
}

#[test]
fn rust_hypothesis_ledger_matches_python_oracle_lifecycle_and_rejections() {
    let build_hash = "12fe6958abcdef012345678900112233";
    let findings = vec![
        DiffFindingInput {
            classification: "matched".to_string(),
            class_name: "Duel".to_string(),
            method_name: "GetRound".to_string(),
            detail: "identical body".to_string(),
        },
        DiffFindingInput {
            classification: "candidate".to_string(),
            class_name: "Duel".to_string(),
            method_name: "ReadCombatants".to_string(),
            detail: "body hash differed (+8 stride)".to_string(),
        },
        DiffFindingInput {
            classification: "removed".to_string(),
            class_name: "Window".to_string(),
            method_name: "LegacyRead".to_string(),
            detail: "not found in candidate decompile".to_string(),
        },
        DiffFindingInput {
            classification: "added".to_string(),
            class_name: "CombatHand".to_string(),
            method_name: "ReadPipCount".to_string(),
            detail: "new method in candidate build \u{e9} \u{2014} \u{1f600} \u{7f} \u{1b}"
                .to_string(),
        },
    ];

    // Execute lifecycle in Rust.
    let mut rust_ledger = HypothesisLedger::new();
    let empty_blockers_rust = rust_ledger.promotion_blockers(build_hash);
    let created = rust_ledger
        .add_findings(build_hash, &findings)
        .expect("rust add_findings");
    assert_eq!(created.len(), 3);
    // Idempotent re-add.
    assert!(rust_ledger
        .add_findings(build_hash, &findings)
        .expect("rust re-add")
        .is_empty());

    let id_changed = created[0].id.clone();
    let id_removed = created[1].id.clone();
    let id_added = created[2].id.clone();

    assert!(rust_ledger
        .next_investigations(false, Some(build_hash))
        .is_empty());
    assert_eq!(
        rust_ledger
            .next_investigations(true, Some(build_hash))
            .len(),
        3
    );

    // 1. changed -> investigating -> falsify -> holds
    rust_ledger
        .start_investigation(&id_changed, "offline-review-2026-12-02")
        .expect("start changed");
    assert!(rust_ledger
        .resolve_holds(&id_changed, "no falsification")
        .is_err());
    rust_ledger
        .record_falsification_attempt(
            &id_changed,
            "stride differs from +8 in any caller",
            "all 3 callers show exact +8 shift",
        )
        .expect("falsify changed");
    rust_ledger
        .resolve_holds(&id_changed, "decompile + offline fixture match")
        .expect("holds changed");

    // 2. removed -> investigating -> broken
    rust_ledger
        .start_investigation(&id_removed, "offline-review-2026-12-02")
        .expect("start removed");
    rust_ledger
        .resolve_broken(&id_removed, "symbol removed from binary")
        .expect("broken removed");

    // 3. added -> investigating -> falsify -> holds -> reopen
    rust_ledger
        .start_investigation(&id_added, "offline-review-2026-12-02")
        .expect("start added");
    rust_ledger
        .record_falsification_attempt(
            &id_added,
            "new method mutates existing pip table offset",
            "read-only accessor, offset unchanged",
        )
        .expect("falsify added");
    rust_ledger
        .resolve_holds(&id_added, "verified read-only")
        .expect("holds added");
    rust_ledger
        .reopen(&id_added, "needs secondary caller check")
        .expect("reopen added");

    let rust_blockers = rust_ledger.promotion_blockers(build_hash);
    let rust_json_str = rust_ledger.to_json().expect("rust to_json");
    let rust_json_val: Value = serde_json::from_str(&rust_json_str).expect("parse rust json");

    // Execute identical lifecycle in Python oracle (`tools/w101_hypothesis_ledger.py`).
    let tools_dir = repo_root().join("tools");
    let py_script = r#"
import json, sys
sys.path.insert(0, sys.argv[1])
from w101_build_diff import DiffFinding
import w101_hypothesis_ledger as hl

build_hash = "12fe6958abcdef012345678900112233"
findings = [
    DiffFinding("matched", "Duel", "GetRound", "0x1000", "0x1000", "identical body"),
    DiffFinding("candidate", "Duel", "ReadCombatants", "0x2000", "0x2010", "body hash differed (+8 stride)"),
    DiffFinding("removed", "Window", "LegacyRead", "0x3000", None, "not found in candidate decompile"),
    DiffFinding("added", "CombatHand", "ReadPipCount", None, "0x4000", "new method in candidate build é — \U0001f600 \x7f \x1b"),
]

ledger = hl.Ledger()
empty_blockers = ledger.promotion_blockers(build_hash)
created = ledger.add_findings(build_hash, findings)
assert len(created) == 3
assert ledger.add_findings(build_hash, findings) == []

id_changed, id_removed, id_added = [c.id for c in created]
ledger.start_investigation(id_changed, "offline-review-2026-12-02")
ledger.record_falsification_attempt(
    id_changed,
    "stride differs from +8 in any caller",
    "all 3 callers show exact +8 shift",
)
ledger.resolve_holds(id_changed, "decompile + offline fixture match")

ledger.start_investigation(id_removed, "offline-review-2026-12-02")
ledger.resolve_broken(id_removed, "symbol removed from binary")

ledger.start_investigation(id_added, "offline-review-2026-12-02")
ledger.record_falsification_attempt(
    id_added,
    "new method mutates existing pip table offset",
    "read-only accessor, offset unchanged",
)
ledger.resolve_holds(id_added, "verified read-only")
ledger.reopen(id_added, "needs secondary caller check")

out = {
    "empty_blockers": empty_blockers,
    "blockers": ledger.promotion_blockers(build_hash),
    "ledger_json": json.loads(ledger.to_json()),
    "raw_json": ledger.to_json(),
}
print(json.dumps(out))
"#;

    let output = Command::new("python")
        .arg("-c")
        .arg(py_script)
        .arg(&tools_dir)
        .output()
        .expect("invoke python oracle");
    assert!(
        output.status.success(),
        "python oracle failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let py: Value = serde_json::from_slice(&output.stdout).expect("parse python output");

    let py_empty: Vec<String> =
        serde_json::from_value(py["empty_blockers"].clone()).expect("empty");
    let py_blockers: Vec<String> =
        serde_json::from_value(py["blockers"].clone()).expect("blockers");
    let py_ledger_val = &py["ledger_json"];
    let py_raw_json = py["raw_json"].as_str().expect("raw_json");

    assert_eq!(empty_blockers_rust, py_empty);
    assert_eq!(rust_blockers, py_blockers);
    assert_eq!(&rust_json_val, py_ledger_val);
    assert_eq!(rust_json_str, py_raw_json);

    // Rust must also parse the Python-emitted JSON identically.
    let parsed_from_py = HypothesisLedger::from_json(py_raw_json).expect("rust parses py json");
    assert_eq!(parsed_from_py, rust_ledger);

    // Negative tampered-JSON parity: verify Rust and Python reject the exact same invalid states
    // on a fresh un-evidenced open hypothesis (and on tampered IDs / versions).
    let mut fresh = HypothesisLedger::new();
    let fresh_created = fresh
        .add_findings(
            build_hash,
            &[DiffFindingInput {
                classification: "removed".to_string(),
                class_name: "Hud".to_string(),
                method_name: "MissingOrb".to_string(),
                detail: "removed".to_string(),
            }],
        )
        .expect("fresh add");
    let fresh_json = fresh.to_json().expect("fresh json");
    let fresh_id = &fresh_created[0].id;

    let bad_cases = [
        fresh_json.replace("\"status\": \"open\"", "\"status\": \"holds\""),
        fresh_json.replace("\"status\": \"open\"", "\"status\": \"broken\""),
        fresh_json.replace("\"status\": \"open\"", "\"status\": \"investigating\""),
        fresh_json.replace(fresh_id, "ffffffffffff"),
        fresh_json.replace("w101-hypothesis-ledger-v1", "w101-hypothesis-ledger-v99"),
    ];
    for (idx, bad) in bad_cases.iter().enumerate() {
        assert!(
            HypothesisLedger::from_json(bad).is_err(),
            "rust failed to reject tampered case {idx}"
        );
        let py_check = Command::new("python")
            .arg("-c")
            .arg(
                "import sys; sys.path.insert(0, sys.argv[1]); import w101_hypothesis_ledger as hl; hl.Ledger.from_json(sys.argv[2])",
            )
            .arg(&tools_dir)
            .arg(bad)
            .output()
            .expect("invoke python negative check");
        assert!(
            !py_check.status.success(),
            "python unexpectedly accepted tampered case {idx}"
        );
    }
}
