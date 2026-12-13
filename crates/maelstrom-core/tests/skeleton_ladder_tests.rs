//! One game-neutral rung program, written against soft-path tags, decides over the shipped
//! packs' skeleton worlds and asks for cards with filled-in parameters. It withholds a card
//! when a fill-in is missing and refuses programs that would write an observation.

use maelstrom_core::logical_contract::{AttachmentPlane, LogicalKey, LogicalValue, Observation};
use maelstrom_core::native_lexicon::{GameLexiconPack, ShadowEcsWorld};
use maelstrom_core::skeleton_ladder::SkeletonLadderProgram;
use maelstrom_core::tag_db::TagDatabase;

const SEC: u64 = 1_000_000_000;

const PROGRAM: &str = r#"{
  "program_id": "recover-when-low",
  "rungs": [
    {"rung_index": 0, "comment": "low health and not paused: recover",
     "contacts": [{"Compare": {"tag": "/ui/hud/health#obs.vital.health_ratio", "op": "Less", "threshold": 0.3}},
                  {"Xio": {"tag": "cmd.pause"}}],
     "coils": [{"Ote": {"tag": "card.recover"}}]},
    {"rung_index": 1, "comment": "low for 500 ms",
     "contacts": [{"Compare": {"tag": "/ui/hud/health#obs.vital.health_ratio", "op": "Less", "threshold": 0.3}}],
     "coils": [{"Ton": {"timer_tag": "low_hp", "preset_ms": 500.0, "accumulated_ms": 0.0}}]},
    {"rung_index": 2, "comment": "latch a retreat once low has lasted",
     "contacts": [{"Xic": {"tag": "low_hp.DN"}}],
     "coils": [{"Otl": {"tag": "mem.retreat"}}]}
  ],
  "card_coils": [
    {"coil_tag": "card.recover", "card_id": "use_recovery",
     "fill_ins": {"health": {"kind": "tag", "tag": "/ui/hud/health#obs.vital.health_ratio"},
                  "below": {"kind": "const", "value": 0.3}}}
  ]
}"#;

fn tags_for(slug: &str, health: Option<f64>) -> TagDatabase {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
        .join("lexicon.json");
    let raw = std::fs::read_to_string(path).expect("lexicon");
    let mut w =
        ShadowEcsWorld::from_pack(&GameLexiconPack::from_json(&raw).expect("pack")).expect("world");
    if let Some(h) = health {
        w.ingest_observation(&Observation {
            key: LogicalKey::new("vital.health_ratio").unwrap(),
            value: LogicalValue::Float(h),
            timestamp_ns: SEC,
            plane: AttachmentPlane::Surface,
            source: "test".into(),
            epoch_generation: 1,
        })
        .unwrap();
    }
    let mut db = TagDatabase::new();
    db.sync_skeleton_tags(w.project_path_tags(SEC, 2 * SEC));
    db
}

#[test]
fn one_program_decides_for_every_pack_that_mounts_the_labels() {
    for slug in ["w101", "minecraft"] {
        let mut p = SkeletonLadderProgram::from_json(PROGRAM).unwrap();
        let low = p.scan(&tags_for(slug, Some(0.2)), 16.0);
        assert_eq!(low.requests.len(), 1, "{slug}: {low:?}");
        assert_eq!(low.requests[0].card_id, "use_recovery");
        assert_eq!(low.requests[0].params["health"], 0.2);
        assert_eq!(low.requests[0].params["below"], 0.3);

        let mut p = SkeletonLadderProgram::from_json(PROGRAM).unwrap();
        let fine = p.scan(&tags_for(slug, Some(0.8)), 16.0);
        assert!(
            fine.requests.is_empty() && fine.withheld.is_empty(),
            "{slug}: {fine:?}"
        );
    }
}

#[test]
fn no_reading_and_an_explicit_pause_ask_for_nothing() {
    let mut p = SkeletonLadderProgram::from_json(PROGRAM).unwrap();
    let r = p.scan(&tags_for("minecraft", None), 16.0);
    assert!(
        r.requests.is_empty() && r.energized_rungs.is_empty(),
        "{r:?}"
    );

    let mut paused = tags_for("w101", Some(0.2));
    paused.set_tag("cmd.pause", 1.0);
    assert!(p.scan(&paused, 16.0).requests.is_empty());
}

#[test]
fn a_missing_fill_in_withholds_the_card() {
    // Minecraft mounts no secondary pool, so a card filled from it cannot run there.
    let raw = PROGRAM.replace(
        r#""below": {"kind": "const", "value": 0.3}"#,
        r#""mana": {"kind": "tag", "tag": "/ui/hud/secondary#obs.vital.secondary_ratio"}"#,
    );
    let mut p = SkeletonLadderProgram::from_json(&raw).unwrap();
    let r = p.scan(&tags_for("minecraft", Some(0.2)), 16.0);
    assert!(r.requests.is_empty(), "{r:?}");
    assert_eq!(r.withheld.len(), 1);
    assert_eq!(
        r.withheld[0].missing,
        vec!["/ui/hud/secondary#obs.vital.secondary_ratio".to_string()]
    );
}

#[test]
fn timers_and_latches_persist_between_scans_until_reset() {
    let mut p = SkeletonLadderProgram::from_json(PROGRAM).unwrap();
    let low = tags_for("w101", Some(0.2));
    for _ in 0..3 {
        p.scan(&low, 200.0);
    }
    assert_eq!(p.memory().get("low_hp.DN"), Some(&1.0));
    assert_eq!(p.memory().get("mem.retreat"), None);
    // The latch is set on the scan after the timer is done (the 3-phase scan reads the
    // previous output image).
    p.scan(&low, 200.0);
    assert_eq!(p.memory().get("mem.retreat"), Some(&1.0));
    // Health recovers: the timer drops, the latch holds.
    p.scan(&tags_for("w101", Some(0.9)), 200.0);
    assert_eq!(p.memory().get("low_hp.DN"), Some(&0.0));
    assert_eq!(p.memory().get("mem.retreat"), Some(&1.0));
    p.reset();
    assert!(p.memory().is_empty());
}

#[test]
fn programs_that_write_observations_or_dangle_are_refused() {
    let cases = [
        (
            r#"{"Ote": {"tag": "card.recover"}}"#,
            r#"{"Ote": {"tag": "/ui/hud/health#obs.vital.health_ratio"}}"#,
        ),
        (
            r#"{"Ote": {"tag": "card.recover"}}"#,
            r#"{"Ote": {"tag": "sys.health_pct"}}"#,
        ),
        (
            r#"{"Ote": {"tag": "card.recover"}}"#,
            r#"{"Ote": {"tag": "card.other"}}"#,
        ),
        (r#""coil_tag": "card.recover""#, r#""coil_tag": "recover""#),
    ];
    for (from, to) in cases {
        let raw = PROGRAM.replacen(from, to, 1);
        assert_ne!(raw, PROGRAM, "case did not apply: {to}");
        assert!(
            SkeletonLadderProgram::from_json(&raw).is_err(),
            "accepted: {to}"
        );
    }
}
