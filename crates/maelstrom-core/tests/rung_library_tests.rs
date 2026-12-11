//! The neutral rung library: every program loads, W101 can feed `vitals_recovery`, and the
//! program decides from the pack's own policy tags, never firing on a missing reading.

use std::collections::BTreeSet;

use maelstrom_core::ladder_logic::{LadderCoil, LadderRung};
use maelstrom_core::native_lexicon::{GameLexiconPack, ShadowEcsWorld};
use maelstrom_core::policy_tables::policy_tags;
use maelstrom_core::rung_library::{
    instantiate, is_template, placeholders, program, unmet_inputs, LIBRARY,
};

fn params(kv: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    kv.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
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
    for (id, text) in LIBRARY {
        if is_template(id) {
            let all: std::collections::BTreeMap<String, String> = placeholders(text)
                .into_iter()
                .map(|n| (n, "x".to_string()))
                .collect();
            instantiate(id, &all).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!(
                program(id).is_err(),
                "{id}: a template must be instantiated"
            );
        } else {
            program(id).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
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

#[test]
fn ctu_counts_rising_edges_and_res_clears() {
    let rung = LadderRung::new(0, "count")
        .with_contact(maelstrom_core::ladder_logic::LadderContact::Xic {
            tag: "pulse".into(),
        })
        .with_coil(LadderCoil::Ctu {
            counter_tag: "c".into(),
            preset: 2.0,
        });
    let reset = LadderRung::new(1, "reset")
        .with_contact(maelstrom_core::ladder_logic::LadderContact::Xic {
            tag: "clear".into(),
        })
        .with_coil(LadderCoil::Res {
            counter_tag: "c".into(),
        });
    let mut mem = std::collections::BTreeMap::new();
    let mut step = |pulse: f64, clear: f64| {
        let mut image = mem.clone();
        image.insert("pulse".to_string(), pulse);
        image.insert("clear".to_string(), clear);
        maelstrom_core::ladder_logic::scan_cycle_3_phase(
            &[rung.clone(), reset.clone()],
            &image,
            &mut mem,
            16.0,
        );
        (mem["c.ACC"], mem["c.DN"])
    };
    assert_eq!(step(1.0, 0.0), (1.0, 0.0));
    assert_eq!(step(1.0, 0.0), (1.0, 0.0), "held high counts once");
    assert_eq!(step(0.0, 0.0), (1.0, 0.0));
    assert_eq!(step(1.0, 0.0), (2.0, 1.0), "second edge reaches the preset");
    assert_eq!(step(0.0, 1.0), (0.0, 0.0), "reset clears");
}

/// W101's silver chest under the neutral template: the pack's cap of 2 failures locks out,
/// the pack's 300 s cooldown unlocks, and a success clears the count.
#[test]
fn retry_lockout_follows_the_w101_silver_chest_policy() {
    let policy: Vec<(String, f64)> = policy("w101")
        .into_iter()
        .filter(|(n, _)| n.starts_with("/policy/silver_chest#"))
        .collect();
    assert_eq!(policy.len(), 2, "{policy:?}");
    let mut p =
        instantiate("retry_lockout", &params(&[("domain", "silver_chest")])).expect("program");
    let mut scan = |failed: bool, succeeded: bool, dt: f64| {
        let mut tags = policy.clone();
        tags.push((
            "/ui/minigame#obs.activity.failed".into(),
            f64::from(u8::from(failed)),
        ));
        tags.push((
            "/ui/minigame#obs.activity.succeeded".into(),
            f64::from(u8::from(succeeded)),
        ));
        let mut db = TagDatabase::new();
        db.sync_skeleton_tags(tags);
        !p.scan(&db, dt).requests.is_empty()
    };
    assert!(scan(false, false, 16.0), "attempts allowed at start");
    scan(true, false, 16.0);
    scan(false, false, 16.0);
    assert!(scan(false, false, 16.0), "one failure is under the cap");
    scan(true, false, 16.0);
    scan(false, false, 16.0);
    scan(false, false, 16.0);
    assert!(!scan(false, false, 16.0), "two failures lock out");
    // 299 s of lockout is not enough; the 300 s cooldown from the pack ends it.
    assert!(!scan(false, false, 299_000.0));
    scan(false, false, 2_000.0);
    // Each scan reads the last scan's outputs: the unlock lands one scan after the cooldown
    // fills, and attempts reopen on the scan after that.
    assert!(!scan(false, false, 16.0), "unlock scan");
    assert!(scan(false, false, 16.0), "cooldown elapsed: attempts again");
    // The count started afresh: one new failure stays under the cap.
    scan(true, false, 16.0);
    scan(false, false, 16.0);
    assert!(scan(false, false, 16.0));
    // A success clears it, so two more failures are needed to lock out again.
    scan(false, true, 16.0);
    scan(true, false, 16.0);
    scan(false, false, 16.0);
    assert!(scan(false, false, 16.0), "success reset the count");

    // Without the policy mount, no attempt is ever allowed.
    let mut bare =
        instantiate("retry_lockout", &params(&[("domain", "silver_chest")])).expect("program");
    assert!(bare.scan(&TagDatabase::new(), 16.0).requests.is_empty());
}

/// W101's bazaar under the neutral reserve and cap templates: buy at or above the 5000 gold
/// reserve, sell below the 500000 cap, nothing without a gold reading.
#[test]
fn resource_reserve_and_cap_follow_the_w101_bazaar_policy() {
    let policy = policy("w101");
    let mut reserve = instantiate(
        "resource_reserve",
        &params(&[("domain", "bazaar"), ("pool", "currency")]),
    )
    .expect("reserve");
    let mut cap = instantiate(
        "resource_cap",
        &params(&[("domain", "bazaar"), ("pool", "currency")]),
    )
    .expect("cap");
    let mut run = |gold: Option<f64>| {
        let mut tags = policy.clone();
        if let Some(g) = gold {
            tags.push(("/ui/hud/resources/currency#obs.res.amount".into(), g));
        }
        let mut db = TagDatabase::new();
        db.sync_skeleton_tags(tags);
        let spend = reserve.scan(&db, 16.0).requests;
        let gather = cap.scan(&db, 16.0).requests;
        (
            spend.len(),
            gather.len(),
            spend.first().map(|r| r.params.clone()),
        )
    };
    let (spend, gather, params) = run(Some(4_999.0));
    assert_eq!(
        (spend, gather, params),
        (0, 1, None),
        "under the reserve: sell only"
    );
    let (spend, gather, params) = run(Some(5_000.0));
    assert_eq!((spend, gather), (1, 1));
    let params = params.expect("fill-ins");
    assert_eq!((params["amount"], params["reserve"]), (5_000.0, 5_000.0));
    assert_eq!(run(Some(500_000.0)).1, 0, "at the cap: no selling");
    assert_eq!(run(None).0 + run(None).1, 0, "no gold reading, no trade");
}

#[test]
fn template_parameters_must_match_exactly() {
    assert!(instantiate("resource_reserve", &params(&[("domain", "bazaar")])).is_err());
    assert!(instantiate(
        "resource_reserve",
        &params(&[("domain", "bazaar"), ("pool", "currency"), ("extra", "x")])
    )
    .is_err());
    assert!(instantiate(
        "resource_reserve",
        &params(&[("domain", "Bazaar"), ("pool", "x")])
    )
    .is_err());
    assert!(
        program("resource_reserve").is_err(),
        "a template needs its parameters"
    );
    assert!(placeholders(r#"{ "a": "{domain}", "b": {"c": 1} }"#).len() == 1);
}
