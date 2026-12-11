//! The neutral rung library: every program loads, W101 can feed `vitals_recovery`, and the
//! program decides from the pack's own policy tags, never firing on a missing reading.

use std::collections::BTreeSet;

use maelstrom_core::native_lexicon::{GameLexiconPack, ShadowEcsWorld};
use maelstrom_core::policy_tables::policy_tags;
use maelstrom_core::rung_library::{program, unmet_inputs, LIBRARY};
use maelstrom_core::tag_db::TagDatabase;

fn pack_dir(slug: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
}

fn policy(slug: &str) -> Vec<(String, f64)> {
    let raw = std::fs::read_to_string(pack_dir(slug).join("lexicon.json")).expect("lexicon");
    let pack = GameLexiconPack::from_json(&raw).expect("pack");
    let mut out = Vec::new();
    for p in &pack.policy_mounts {
        let text = std::fs::read_to_string(pack_dir(slug).join(&p.source)).expect("source");
        out.extend(policy_tags(p, &serde_json::from_str(&text).expect("json")).expect("policy"));
    }
    out
}

#[test]
fn every_library_program_loads_and_w101_feeds_vitals_recovery() {
    for (id, _) in LIBRARY {
        program(id).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    let p = program("vitals_recovery").expect("program");
    let raw = std::fs::read_to_string(pack_dir("w101").join("lexicon.json")).expect("lexicon");
    let world = ShadowEcsWorld::from_pack(&GameLexiconPack::from_json(&raw).unwrap()).unwrap();
    let names: BTreeSet<String> = policy("w101").into_iter().map(|(n, _)| n).collect();
    assert!(unmet_inputs(&p, |path| world.entity_by_path(path).is_some(), &names).is_empty());
    // Without the policy mount the program cannot run on W101.
    let unmet = unmet_inputs(
        &p,
        |path| world.entity_by_path(path).is_some(),
        &BTreeSet::new(),
    );
    assert_eq!(
        unmet,
        [
            "/policy/vitals#min_safe_health_ratio",
            "/policy/vitals#min_safe_secondary_ratio"
        ]
    );
}

#[test]
fn vitals_recovery_decides_from_the_pack_floor_like_the_adapter_did() {
    let floors = policy("w101");
    let scan = |health: Option<f64>, secondary: Option<f64>| {
        let mut tags = floors.clone();
        if let Some(h) = health {
            tags.push(("/ui/hud/health#obs.vital.health_ratio".into(), h));
        }
        if let Some(s) = secondary {
            tags.push(("/ui/hud/secondary#obs.vital.secondary_ratio".into(), s));
        }
        let mut db = TagDatabase::new();
        db.sync_skeleton_tags(tags);
        let mut p = program("vitals_recovery").expect("program");
        p.scan(&db, 16.0)
            .requests
            .into_iter()
            .map(|r| r.coil_tag)
            .collect::<Vec<_>>()
    };
    // The W101 floors are 0.25 health and 0.10 secondary, read from vitals_policy.json.
    assert_eq!(scan(Some(0.24), Some(0.5)), ["card.recover_health"]);
    assert!(
        scan(Some(0.25), Some(0.5)).is_empty(),
        "at the floor is safe"
    );
    assert_eq!(scan(Some(0.9), Some(0.05)), ["card.recover_secondary"]);
    assert!(scan(None, None).is_empty(), "no reading, no recovery");
}
