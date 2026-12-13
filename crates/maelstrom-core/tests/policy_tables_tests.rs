//! The `/policy/<domain>` slot: a pack's thresholds become soft-path tags, and a rung compares
//! a live reading against one with `CompareTags`, firing only when both are present.

use maelstrom_core::ladder_logic::{CompareOp, LadderContact};
use maelstrom_core::native_lexicon::GameLexiconPack;
use maelstrom_core::policy_tables::{policy_tags, PolicyMountSpec};
use maelstrom_core::skeleton_ladder::SkeletonLadderProgram;
use maelstrom_core::tag_db::TagDatabase;

fn pack_dir(slug: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
}

fn w101_policy_tags() -> std::collections::BTreeMap<String, f64> {
    let raw = std::fs::read_to_string(pack_dir("w101").join("lexicon.json")).expect("lexicon");
    let pack = GameLexiconPack::from_json(&raw).expect("pack");
    let mut out = std::collections::BTreeMap::new();
    for p in &pack.policy_mounts {
        let text = std::fs::read_to_string(pack_dir("w101").join(&p.source)).expect("source");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("json");
        out.extend(policy_tags(p, &doc).expect("policy"));
    }
    out
}

#[test]
fn w101_policies_become_tags_and_runtime_counters_stay_out() {
    let tags = w101_policy_tags();
    // The pack's own key names map onto the neutral keys library programs read.
    assert_eq!(tags.get("/policy/gardening#min_reserve"), Some(&10.0));
    assert!(!tags.contains_key("/policy/gardening#min_energy_reserve"));
    assert_eq!(tags.get("/policy/bazaar#max_cap"), Some(&500_000.0));
    assert_eq!(tags.get("/policy/fishing#min_reserve"), Some(&3.0));
    assert_eq!(tags.get("/policy/gardening#auto_cure_pests"), Some(&1.0));
    assert_eq!(tags.get("/policy/silver_chest#max_retries"), Some(&2.0));
    // A counter stored beside the policy is state, not a threshold.
    assert!(!tags.contains_key("/policy/silver_chest#current_attempts"));
}

fn spec(raw: &str) -> PolicyMountSpec {
    serde_json::from_str(raw).expect("spec")
}

const PROGRAM: &str = r#"{
  "program_id": "low_stamina_rest",
  "rungs": [
    {"rung_index": 0, "comment": "stamina under the pack's own floor",
     "contacts": [{"CompareTags": {"tag": "/ui/hud/stamina#obs.vital.stamina_ratio", "op": "Less",
                                   "other": "/policy/rest#min_stamina_ratio"}}],
     "coils": [{"Ote": {"tag": "card.rest"}}]}
  ],
  "card_coils": [{"coil_tag": "card.rest", "card_id": "rest", "fill_ins": {}}]
}"#;

#[test]
fn a_rung_compares_a_reading_against_a_policy_and_never_fires_on_a_missing_side() {
    let rest = spec(
        r#"{ "mount_id": "t", "source": "t.json", "object": "/policy", "domain": "rest", "status": "Candidate" }"#,
    );
    let doc =
        serde_json::json!({ "policy": { "min_stamina_ratio": 0.25, "label": "text is skipped" } });
    let policy = policy_tags(&rest, &doc).expect("policy");
    assert_eq!(
        policy,
        [("/policy/rest#min_stamina_ratio".to_string(), 0.25)]
    );

    let scan = |reading: Option<f64>, with_policy: bool| {
        let mut db = TagDatabase::new();
        let mut tags: Vec<(String, f64)> = Vec::new();
        if let Some(r) = reading {
            tags.push(("/ui/hud/stamina#obs.vital.stamina_ratio".into(), r));
        }
        if with_policy {
            tags.extend(policy.iter().cloned());
        }
        db.sync_skeleton_tags(tags);
        let mut program = SkeletonLadderProgram::from_json(PROGRAM).expect("program");
        program.scan(&db, 16.0).requests.len()
    };
    assert_eq!(scan(Some(0.1), true), 1);
    assert_eq!(scan(Some(0.5), true), 0);
    assert_eq!(scan(None, true), 0, "no reading, no rest");
    assert_eq!(scan(Some(0.1), false), 0, "no policy, no rest");

    let contact = LadderContact::CompareTags {
        tag: "a".into(),
        op: CompareOp::GreaterEqual,
        other: "b".into(),
    };
    let image = std::collections::BTreeMap::from([("a".to_string(), 2.0), ("b".to_string(), 2.0)]);
    assert!(contact.evaluate(&image));
}

#[test]
fn malformed_policy_mounts_are_refused() {
    let base = r#"{ "mount_id": "t", "source": "t.json", "object": "/p", "domain": "d", "status": "Candidate" }"#;
    let doc = serde_json::json!({ "p": { "x": 1 }, "q": { "name": "only text" } });
    assert!(policy_tags(&spec(base), &doc).is_ok());
    assert!(
        policy_tags(&spec(&base.replace("\"/p\"", "\"/missing\"")), &doc)
            .unwrap_err()
            .contains("no object")
    );
    assert!(policy_tags(&spec(&base.replace("\"/p\"", "\"/q\"")), &doc)
        .unwrap_err()
        .contains("no thresholds"));
    let keyed = base.replace("\"status\"", "\"keys\": [\"y\"], \"status\"");
    assert!(policy_tags(&spec(&keyed), &doc)
        .unwrap_err()
        .contains("'y'"));
    assert!(spec(&base.replace("\"d\"", "\"Bad Domain\""))
        .validate()
        .is_err());
    assert!(spec(&base.replace("t.json", "../t.json"))
        .validate()
        .is_err());
}

#[test]
fn a_rename_must_name_a_mounted_key_stay_neutral_and_not_collide() {
    let doc: serde_json::Value =
        serde_json::from_str(r#"{ "policy": { "floor": 3, "min_reserve": 4 } }"#).unwrap();
    let with = |rename: &str| {
        spec(&format!(
            r#"{{ "mount_id": "t", "source": "t.json", "object": "/policy", "domain": "d", "rename": {rename}, "status": "Candidate" }}"#
        ))
    };
    let ok = policy_tags(&with(r#"{ "floor": "min_floor" }"#), &doc).expect("rename");
    assert!(ok.iter().any(|(n, v)| n == "/policy/d#min_floor" && *v == 3.0));
    assert!(policy_tags(&with(r#"{ "absent": "x" }"#), &doc).is_err());
    assert!(policy_tags(&with(r#"{ "floor": "min_reserve" }"#), &doc).is_err());
    assert!(with(r#"{ "floor": "Bad Key" }"#).validate().is_err());
}
