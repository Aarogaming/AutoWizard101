//! The skeleton-to-tag bridge over the shipped packs: a reading mounted by any pack becomes
//! a soft-path tag (`<path>#<label>`) that one game-neutral rung can read, and a reading that
//! stops arriving disappears instead of holding its last value.

use std::collections::BTreeMap;

use maelstrom_core::ladder_logic::{CompareOp, LadderContact};
use maelstrom_core::logical_contract::{AttachmentPlane, LogicalKey, LogicalValue, Observation};
use maelstrom_core::native_lexicon::{skeleton_tag_name, GameLexiconPack, ShadowEcsWorld};
use maelstrom_core::tag_db::TagDatabase;

const SEC: u64 = 1_000_000_000;

fn world(slug: &str) -> ShadowEcsWorld {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
        .join("lexicon.json");
    let raw = std::fs::read_to_string(&path).expect("lexicon");
    ShadowEcsWorld::from_pack(&GameLexiconPack::from_json(&raw).expect("pack")).expect("world")
}

fn obs(key: &str, value: LogicalValue, ts: u64, plane: AttachmentPlane) -> Observation {
    Observation {
        key: LogicalKey::new(key).expect("key"),
        value,
        timestamp_ns: ts,
        plane,
        source: "test".into(),
        epoch_generation: 1,
    }
}

fn tags(w: &ShadowEcsWorld, now: u64) -> BTreeMap<String, f64> {
    w.project_path_tags(now, 2 * SEC).into_iter().collect()
}

#[test]
fn one_health_rung_reads_every_pack_that_mounts_health() {
    let health = skeleton_tag_name("/ui/hud/health", "obs.vital.health_ratio");
    let low = LadderContact::Compare {
        tag: health.clone(),
        op: CompareOp::Less,
        threshold: 0.3,
    };
    for slug in ["w101", "minecraft"] {
        let mut w = world(slug);
        let n = w
            .ingest_observation(&obs(
                "vital.health_ratio",
                LogicalValue::Float(0.2),
                SEC,
                AttachmentPlane::Surface,
            ))
            .unwrap();
        assert_eq!(n, 1, "{slug}: exactly the health node takes the reading");
        let t = tags(&w, SEC);
        assert_eq!(t.get(&health), Some(&0.2), "{slug}: {t:?}");
        assert!(low.evaluate(&t), "{slug}");
    }
}

#[test]
fn memory_pose_lands_on_the_player_only() {
    let mut w = world("minecraft");
    let n = w
        .ingest_observation(&obs(
            "world.player.pose_xyz",
            LogicalValue::Vec3([10.5, 65.62, -3.0]),
            SEC,
            AttachmentPlane::Process,
        ))
        .unwrap();
    assert_eq!(n, 1, "the save spawn point must not take the live pose");
    let t = tags(&w, SEC);
    let base = skeleton_tag_name("/world/active_zone/player", "backend.spatial.pose3d");
    assert_eq!(t.get(&format!("{base}.x")), Some(&10.5));
    assert_eq!(t.get(&format!("{base}.y")), Some(&65.62));
    assert_eq!(t.get(&format!("{base}.z")), Some(&-3.0));
    let spawn = skeleton_tag_name("/world/active_zone", "backend.spatial.pose3d");
    assert!(!t.contains_key(&format!("{spawn}.x")), "{t:?}");
}

#[test]
fn a_stale_reading_leaves_the_tags_and_satisfies_no_rung() {
    let health = skeleton_tag_name("/ui/hud/health", "obs.vital.health_ratio");
    let mut w = world("w101");
    w.ingest_observation(&obs(
        "vital.health_ratio",
        LogicalValue::Float(0.2),
        SEC,
        AttachmentPlane::Surface,
    ))
    .unwrap();
    let mut db = TagDatabase::new();
    db.sync_skeleton_tags(w.project_path_tags(SEC, 2 * SEC));
    assert_eq!(db.get_tag(&health), 0.2);

    // Ten seconds later with no new reading: the tag is gone, and neither a "low" nor a
    // "not low" contact may fire on a health nobody measured.
    db.sync_skeleton_tags(w.project_path_tags(11 * SEC, 2 * SEC));
    assert!(!db.raw_tags().contains_key(&health), "{:?}", db.raw_tags());
    for op in [CompareOp::Less, CompareOp::GreaterEqual] {
        let c = LadderContact::Compare {
            tag: health.clone(),
            op,
            threshold: 0.3,
        };
        assert!(
            !c.evaluate(db.raw_tags()),
            "{op:?} fired on an absent reading"
        );
    }
    assert!(!LadderContact::Xio { tag: health }.evaluate(db.raw_tags()));
    // Non-skeleton tags are untouched by the sync.
    assert!(db.raw_tags().contains_key("sys.is_focused"));
}

#[test]
fn dodge_score_text_gives_only_a_presence_tag() {
    let mut w = world("dodge");
    let n = w
        .ingest_observation(&obs(
            "dodge.score_text",
            LogicalValue::Text("12".into()),
            SEC,
            AttachmentPlane::Surface,
        ))
        .unwrap();
    assert_eq!(n, 1);
    // The words stay on the node: "12" is never parsed into a number. The only tag is
    // `.present`, so a rung can ask whether the text is showing.
    let score: Vec<(String, f64)> = tags(&w, SEC)
        .into_iter()
        .filter(|(k, _)| k.starts_with("/ui/hud/score#"))
        .collect();
    assert_eq!(score.len(), 1, "{score:?}");
    assert!(score[0].0.ends_with(".present") && (score[0].1 - 1.0).abs() < f64::EPSILON);
}

/// Minecraft's entity array, end to end on pack data alone: bytes decode by the memory
/// profile's collection spec, the lexicon's collection mount turns each record into an
/// instance under the occupants node, and the instances project as soft-path tags with a
/// count. A fresh, shorter list removes instances, and a stale sync takes them all out.
#[test]
fn occupant_instances_come_from_pack_data_and_leave_when_stale() {
    use maelstrom_core::logical_contract::LogicalKey;
    use maelstrom_core::memory_plane::{decode_collection_records, MemoryPlaneProfile};

    let games = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/minecraft");
    let profile = MemoryPlaneProfile::from_json(
        &std::fs::read_to_string(games.join("memory-bindings.json")).unwrap(),
    )
    .unwrap();
    let key = "world.occupants.hitboxes";
    let spec = &profile.collections[&LogicalKey::new(key).unwrap()];

    let mut buf = vec![0u8; 0x98 * 3];
    let mut put = |rec: usize, word: usize, v: f32| {
        let at = rec * 0x98 + word * 4;
        buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    };
    for (rec, x) in [(0usize, 10.0f32), (1, 20.0)] {
        for (w, v) in [
            (0, x),
            (1, -60.0),
            (2, 5.0),
            (3, x + 0.9),
            (4, -59.1),
            (5, 5.9),
        ] {
            put(rec, w, v);
        }
        put(rec, 12, 0.1);
    }
    let records = decode_collection_records(spec, &buf);
    assert_eq!(records.len(), 2);

    let mut w = world("minecraft");
    w.sync_collection_instances(key, &records, SEC).unwrap();
    let t = tags(&w, SEC);
    let count = skeleton_tag_name("/world/active_zone/occupants", "live.count");
    assert_eq!(t.get(&count), Some(&2.0), "{t:?}");
    let second_min = skeleton_tag_name(
        "/world/active_zone/occupants/live-1",
        "backend.spatial.aabb_min",
    );
    assert_eq!(t.get(&format!("{second_min}.x")), Some(&20.0));
    let vel = skeleton_tag_name(
        "/world/active_zone/occupants/live-0",
        "backend.spatial.velocity3d",
    );
    assert!((t[&format!("{vel}.x")] - 0.1).abs() < 1e-6);

    // One creature left the list: its instance leaves the world.
    w.sync_collection_instances(key, &records[..1], 2 * SEC)
        .unwrap();
    let t = tags(&w, 2 * SEC);
    assert_eq!(t.get(&count), Some(&1.0));
    assert!(!t
        .keys()
        .any(|k| k.starts_with("/world/active_zone/occupants/live-1")));
    assert!(w
        .entity_by_path("/world/active_zone/occupants/live-1")
        .is_none());

    // No sync for longer than the age limit: no count and no instance tags.
    let t = tags(&w, 10 * SEC);
    assert!(!t.contains_key(&count));
    assert!(!t
        .keys()
        .any(|k| k.starts_with("/world/active_zone/occupants/live-")));

    // A backwards sync and an unmounted key are refused.
    assert!(w.sync_collection_instances(key, &records, SEC).is_err());
    assert!(w
        .sync_collection_instances("world.nothing", &records, 3 * SEC)
        .is_err());
    // W101 and Dodge declare no collection mount yet, so nothing reads this key there.
    assert!(world("dodge")
        .sync_collection_instances(key, &records, SEC)
        .is_err());
}

/// Collection mounts are refused when they would read memory in a mode that forbids it,
/// store a field under a non-backend label, or hang under a node the presets never create.
#[test]
fn malformed_collection_mounts_are_refused() {
    let raw = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/minecraft/lexicon.json"),
    )
    .unwrap();
    for (from, to) in [
        (
            r#""backend.spatial.velocity3d""#,
            r#""obs.vital.health_ratio""#,
        ),
        (
            r#""instance_prefix": "live""#,
            r#""instance_prefix": "live-1""#,
        ),
        (
            r#""parent_skeleton_path": "/world/active_zone/occupants","#,
            r#""parent_skeleton_path": "/world/nowhere","#,
        ),
    ] {
        let bad = raw.replacen(from, to, 1);
        assert_ne!(bad, raw, "case did not apply: {to}");
        let built = GameLexiconPack::from_json(&bad).and_then(|p| ShadowEcsWorld::from_pack(&p));
        assert!(built.is_err(), "accepted: {to}");
    }
    // Save-only mode: the memory backend mount and the collection mount are both refused.
    let save_only = raw.replacen(
        r#""mode": "memory_and_ui_tree""#,
        r#""mode": "save_and_package_only""#,
        1,
    );
    assert!(GameLexiconPack::from_json(&save_only)
        .and_then(|p| p.validate())
        .is_err());
}
