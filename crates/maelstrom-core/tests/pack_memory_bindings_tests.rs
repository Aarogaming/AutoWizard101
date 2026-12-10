//! Every game pack's `memory-bindings.json` must pass the skeleton's own memory-plane
//! validation (build pin, chain length, RVA, value type, bounds), not just have its keys
//! named by a lexicon mount. Runs over all packs so a binding added for one adapter is held to
//! the same rules as every other.

use maelstrom_core::memory_plane::MemoryPlaneProfile;

#[test]
fn every_pack_memory_binding_profile_validates() {
    let games = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
    let mut checked = 0;
    for entry in std::fs::read_dir(&games).expect("games dir") {
        let path = entry.expect("entry").path().join("memory-bindings.json");
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let profile = MemoryPlaneProfile::from_json(&raw)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        profile
            .validate()
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        checked += 1;
    }
    // W101 and Minecraft both ship one; a silent zero would make this test vacuous.
    assert!(checked >= 2, "only {checked} memory-bindings.json checked");
}

/// Minecraft's entity array is pack data: the generic decoder reads Bedrock-shaped records
/// (box at words 0..6, velocity at words 12..15, stride 0x98, live 2026-12-09) and stops at
/// the first implausible slot.
#[test]
fn minecraft_entity_records_decode_from_pack_data() {
    use maelstrom_core::logical_contract::{LogicalKey, LogicalValue};
    use maelstrom_core::memory_plane::decode_collection_records;

    let raw = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../games/minecraft/memory-bindings.json"),
    )
    .expect("minecraft memory bindings");
    let profile = MemoryPlaneProfile::from_json(&raw).expect("valid");
    let spec = &profile.collections[&LogicalKey::new("world.occupants.hitboxes").unwrap()];

    let mut buf = vec![0u8; 0x98 * 3];
    let mut put = |rec: usize, word: usize, v: f32| {
        let at = rec * 0x98 + word * 4;
        buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    };
    // Record 0: a pig (0.9 wide, 0.9 tall) standing at feet y=-60, drifting along x.
    for (w, v) in [
        (0, 10.0),
        (1, -60.0),
        (2, 5.0),
        (3, 10.9),
        (4, -59.1),
        (5, 5.9),
    ] {
        put(0, w, v);
    }
    put(0, 12, 0.05);
    put(0, 13, -0.08);
    // Record 1: a zombie (0.6 x 1.95).
    for (w, v) in [
        (0, 2.0),
        (1, -60.0),
        (2, 2.0),
        (3, 2.6),
        (4, -58.05),
        (5, 2.6),
    ] {
        put(1, w, v);
    }
    // Record 2: zeros, an inverted/empty box: the end of the live entries.
    let recs = decode_collection_records(spec, &buf);
    assert_eq!(recs.len(), 2, "{recs:?}");
    let LogicalValue::Vec3(v) = recs[0]["velocity"] else {
        panic!("velocity is a vec3")
    };
    assert!((v[0] - 0.05).abs() < 1e-6 && (v[1] + 0.08).abs() < 1e-6);
    let (LogicalValue::Vec3(lo), LogicalValue::Vec3(hi)) = (&recs[1]["min"], &recs[1]["max"])
    else {
        panic!("box corners are vec3")
    };
    assert!((hi[1] - lo[1] - 1.95).abs() < 1e-4, "zombie height");
}

/// A collection whose field runs past its stride, or whose anchor is not a vec3 binding, is
/// refused at load.
#[test]
fn malformed_collections_are_refused() {
    let raw = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../games/minecraft/memory-bindings.json"),
    )
    .expect("minecraft memory bindings");
    for (from, to) in [
        (r#""offset": 48"#, r#""offset": 148"#),
        (
            r#""anchor": "world.player.pose_xyz""#,
            r#""anchor": "world.player.yaw""#,
        ),
        (r#""stride": "0x98""#, r#""stride": "0x0""#),
        (r#""max_size": 8.0"#, r#""max_size": -1.0"#),
    ] {
        let bad = raw.replacen(from, to, 1);
        assert_ne!(bad, raw, "case did not apply: {to}");
        assert!(
            MemoryPlaneProfile::from_json(&bad).is_err(),
            "accepted: {to}"
        );
    }
}
