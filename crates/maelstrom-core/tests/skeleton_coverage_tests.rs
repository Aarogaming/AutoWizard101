//! Skeleton coverage over the shipped packs, and the automation it gives a new adapter: every
//! artifact a pack declares is mounted or deferred with a reason, and a new game's empty
//! skeleton is filled from what the shipped packs already mapped.

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::memory_plane::MemoryPlaneProfile;
use maelstrom_core::native_lexicon::GameLexiconPack;
use maelstrom_core::skeleton_coverage::{apply, audit, ArtifactKind, MountProposal, PackListing};

const SLUGS: [&str; 3] = ["dodge", "minecraft", "w101"];

fn read(slug: &str, file: &str) -> Option<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
        .join(file);
    std::fs::read_to_string(path).ok()
}

type Shipped = (
    AdapterManifest,
    GameLexiconPack,
    Option<MemoryPlaneProfile>,
    PackListing,
);

/// Top-level file names in a pack directory.
fn files(slug: &str) -> Vec<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug);
    std::fs::read_dir(dir)
        .expect("pack dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
        .collect()
}

/// The pack directory's files and calibrated regions.
fn listing(slug: &str) -> PackListing {
    let hud: Option<serde_json::Value> =
        read(slug, "hud-calib.json").map(|raw| serde_json::from_str(&raw).expect("hud-calib"));
    PackListing::new(files(slug), hud.as_ref())
}

fn shipped() -> Vec<Shipped> {
    SLUGS
        .iter()
        .map(|slug| {
            let manifest =
                AdapterManifest::from_json(&read(slug, "manifest.json").expect("manifest"))
                    .expect("manifest parses");
            let lexicon = GameLexiconPack::from_json(&read(slug, "lexicon.json").expect("lexicon"))
                .expect("lexicon parses");
            let profile = read(slug, "memory-bindings.json")
                .map(|raw| MemoryPlaneProfile::from_json(&raw).expect("profile parses"));
            (manifest, lexicon, profile, listing(slug))
        })
        .collect()
}

#[test]
fn every_shipped_artifact_is_mounted_or_deferred_with_a_reason() {
    let packs = shipped();
    let donors: Vec<&GameLexiconPack> = packs.iter().map(|(_, l, _, _)| l).collect();
    for (manifest, lexicon, profile, files) in &packs {
        let report = audit(lexicon, manifest, profile.as_ref(), files, &donors).expect("audit");
        let open: Vec<String> = report.open().map(|g| g.key()).collect();
        assert!(
            open.is_empty(),
            "{}: open gaps {open:?}",
            lexicon.workspace_id
        );
        assert!(report.artifacts > 0 && report.mounted + report.gaps.len() == report.artifacts);
    }
}

/// A 3D survival game the repo has never seen: its manifest and memory profile are filled in,
/// its skeleton has no mounts. The shipped packs teach it every mount but one.
#[test]
fn a_new_adapter_gets_its_skeleton_filled_from_the_shipped_packs() {
    let packs = shipped();
    let donors: Vec<&GameLexiconPack> = packs.iter().map(|(_, l, _, _)| l).collect();
    let manifest = AdapterManifest::from_json(
        r#"{
          "schema_version": 1, "game_id": "newgame", "pack_revision": "newgame-v0",
          "game_build_fingerprint": "auto", "inherits_skills": [],
          "provides_data": {
            "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hud.hp", "orientation": "horizontal" },
            "hud.prompt_text": { "kind": "ocr_region", "roi_key": "hud.prompt" },
            "fishing.bite_cue": { "kind": "audio_cue", "cue_id": "bite" }
          },
          "requires_functions": {
            "MoveForward": { "trigger": { "Key": 87 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" },
            "MoveBackward": { "trigger": { "Key": 83 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" },
            "MoveLeft": { "trigger": { "Key": 65 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" },
            "Interact": { "trigger": { "Key": 69 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" },
            "CloseScreen": { "trigger": { "Key": 27 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" }
          }
        }"#,
    )
    .expect("manifest");
    // The memory layout is the new game's own; the binding and collection keys are neutral.
    let profile =
        MemoryPlaneProfile::from_json(&read("minecraft", "memory-bindings.json").expect("profile"))
            .expect("profile");
    let mut pack = GameLexiconPack::from_json(
        r#"{
          "schema_version": 1, "workspace_id": "newgame", "pack_revision": "newgame-v0",
          "game_build_fingerprint": "auto",
          "presets": ["vital_hud", "spatial_3d_zone", "modal_slot_inventory"],
          "maelstrom_surface": { "ui_mounts": [], "action_mounts": [] },
          "marionette_process": { "mode": "memory_and_ui_tree", "backend_mounts": [] }
        }"#,
    )
    .expect("pack");

    let report = audit(
        &pack,
        &manifest,
        Some(&profile),
        &PackListing::default(),
        &donors,
    )
    .expect("audit");
    assert_eq!(report.mounted, 0);
    let unproposed: Vec<String> = report
        .gaps
        .iter()
        .filter(|g| g.proposal.is_none())
        .map(|g| g.key())
        .collect();
    // No pack hears a bite cue, so it is left for a person, never guessed.
    assert_eq!(unproposed, ["sensor:fishing.bite_cue"]);

    // A 3D pack learns MoveLeft from the 3D donor, not the 2D arena's avatar path.
    let move_left = report
        .gaps
        .iter()
        .find(|g| g.kind == ArtifactKind::Control && g.id == "MoveLeft")
        .and_then(|g| g.proposal.as_ref());
    match move_left {
        Some(MountProposal::Action(m)) => {
            assert_eq!(m.target_skeleton_path, "/world/active_zone/player");
            assert_eq!(m.act_label.as_str(), "act.navigate.strafe_left");
        }
        other => panic!("MoveLeft proposal: {other:?}"),
    }
    // The ROI comes from this game's manifest, not the donor's calibration.
    let health = report.gaps.iter().find(|g| g.id == "vital.health_ratio");
    match health.and_then(|g| g.proposal.as_ref()) {
        Some(MountProposal::Ui(m)) => {
            assert_eq!(m.skeleton_path, "/ui/hud/health");
            assert_eq!(m.roi_ref.as_deref(), Some("hud.hp"));
        }
        other => panic!("health proposal: {other:?}"),
    }

    let added = apply(&mut pack, &report).expect("apply");
    assert_eq!(added, report.gaps.len() - 1);
    let again = audit(
        &pack,
        &manifest,
        Some(&profile),
        &PackListing::default(),
        &donors,
    )
    .expect("re-audit");
    let open: Vec<String> = again.open().map(|g| g.key()).collect();
    assert_eq!(open, ["sensor:fishing.bite_cue"]);

    // Deferring the last one with a reason closes the pack; the audit then has nothing open.
    pack.deferred_mounts.insert(
        "sensor:fishing.bite_cue".into(),
        "audio cues have no skeleton slot yet".into(),
    );
    pack.validate().expect("valid");
    let closed = audit(
        &pack,
        &manifest,
        Some(&profile),
        &PackListing::default(),
        &donors,
    )
    .expect("closed");
    assert_eq!(closed.open().count(), 0);
}

#[test]
fn a_stale_or_blank_deferral_is_refused() {
    let packs = shipped();
    let (manifest, lexicon, profile, files) = &packs[0];
    assert_eq!(lexicon.workspace_id, "dodge");

    let mut mounted = lexicon.clone();
    mounted
        .deferred_mounts
        .insert("control:MoveUp".into(), "already mounted".into());
    let err = audit(&mounted, manifest, profile.as_ref(), files, &[]).unwrap_err();
    assert!(err.contains("is mounted"), "{err}");

    let mut undeclared = lexicon.clone();
    undeclared
        .deferred_mounts
        .insert("sensor:not.declared".into(), "no such sensor".into());
    let err = audit(&undeclared, manifest, profile.as_ref(), files, &[]).unwrap_err();
    assert!(err.contains("names nothing"), "{err}");

    let mut blank = lexicon.clone();
    blank
        .deferred_mounts
        .insert("control:MoveUp".into(), " ".into());
    assert!(blank.validate().unwrap_err().contains("needs a reason"));
    let mut bad_kind = lexicon.clone();
    bad_kind
        .deferred_mounts
        .insert("widget:MoveUp".into(), "unknown kind".into());
    assert!(bad_kind.validate().is_err());
}

/// Every shipped data file is accounted for: a knowledge mount reads it or the pack says why
/// not. Dropping a mount reopens its file; a mount of a missing file is refused.
#[test]
fn every_pack_file_is_mounted_or_deferred() {
    let packs = shipped();
    let (manifest, w101, profile, files) = packs
        .iter()
        .find(|(_, l, _, _)| l.workspace_id == "w101")
        .expect("w101");
    let file_gaps = |pack: &GameLexiconPack| -> Vec<String> {
        audit(pack, manifest, profile.as_ref(), files, &[])
            .expect("audit")
            .open()
            .filter(|g| g.kind == ArtifactKind::File)
            .map(|g| g.key())
            .collect()
    };
    assert!(file_gaps(w101).is_empty());

    let mut dropped = w101.clone();
    dropped
        .knowledge_mounts
        .retain(|k| k.source != "pet_talents.json");
    assert_eq!(file_gaps(&dropped), ["file:pet_talents.json"]);

    let mut missing = w101.clone();
    missing.knowledge_mounts[0].source = "no_such_file.json".into();
    let err = audit(&missing, manifest, profile.as_ref(), files, &[]).unwrap_err();
    assert!(err.contains("does not have"), "{err}");
}

/// W101's minigame panels and character select land on the two neutral presets, every
/// calibrated region is mounted or deferred, and buttons that spend items stay keep-out.
#[test]
fn calibrated_regions_reach_the_minigame_and_session_select_presets() {
    use maelstrom_core::native_lexicon::ShadowEcsWorld;
    let packs = shipped();
    let (manifest, w101, profile, listing) = packs
        .iter()
        .find(|(_, l, _, _)| l.workspace_id == "w101")
        .expect("w101");
    assert!(listing.rois.len() >= 30, "{:?}", listing.rois);

    let mut world = ShadowEcsWorld::from_pack(w101).expect("world");
    for path in [
        "/ui/minigame/board",
        "/ui/session_select/slots",
        "/ui/session_select/confirm",
    ] {
        assert!(world.entity_by_path(path).is_some(), "{path}");
    }
    world
        .spawn_archetype("w101:ui_pet_games", "p0")
        .expect("spawn");
    let feed = world
        .query(&maelstrom_core::native_lexicon::EcsQuery::new().under("/ui/minigame"))
        .into_iter()
        .find(|n| n.path.ends_with("feed_snack_keep_out"))
        .map(|n| n.path.clone())
        .expect("feed button");
    assert!(world.check_mutation_admissible(&feed).is_err(), "{feed}");

    let roi_gaps = |pack: &GameLexiconPack| -> Vec<String> {
        audit(pack, manifest, profile.as_ref(), listing, &[])
            .expect("audit")
            .open()
            .filter(|g| g.kind == ArtifactKind::Roi)
            .map(|g| g.key())
            .collect()
    };
    assert!(roi_gaps(w101).is_empty());
    let mut dropped = w101.clone();
    dropped
        .maelstrom_surface
        .ui_mounts
        .retain(|m| m.mount_id != "w101.session.play");
    assert_eq!(roi_gaps(&dropped), ["roi:characterSelect.playButton"]);
}

/// Slot 9, skeleton side: secondary bars land on neutral resource pools and the arena gains
/// round and action-point nodes; no calibrated region of either pack is left unmounted.
#[test]
fn resource_pools_and_arena_counters_are_neutral_nodes() {
    use maelstrom_core::native_lexicon::ShadowEcsWorld;
    for (manifest, pack, profile, listing) in &shipped() {
        let world = ShadowEcsWorld::from_pack(pack).expect("world");
        let mounted = |path: &str| {
            pack.maelstrom_surface
                .ui_mounts
                .iter()
                .find(|m| m.skeleton_path == path)
                .and_then(|m| m.obs_label)
                .map(|l| l.as_str().to_string())
        };
        match pack.workspace_id.as_str() {
            "minecraft" => {
                assert_eq!(
                    mounted("/ui/hud/resources/defence").as_deref(),
                    Some("obs.res.defence_ratio")
                );
                assert_eq!(
                    mounted("/ui/hud/resources/progression").as_deref(),
                    Some("obs.res.progression_ratio")
                );
            }
            "w101" => {
                assert_eq!(
                    mounted("/ui/hud/resources/special").as_deref(),
                    Some("obs.res.special_ratio")
                );
                for path in ["/ui/arena/round_counter", "/ui/arena/action_points"] {
                    assert!(world.entity_by_path(path).is_some(), "{path}");
                }
            }
            _ => continue,
        }
        let open_rois: Vec<String> = audit(pack, manifest, profile.as_ref(), listing, &[])
            .expect("audit")
            .open()
            .filter(|g| g.kind == ArtifactKind::Roi)
            .map(|g| g.key())
            .collect();
        assert!(open_rois.is_empty(), "{}: {open_rois:?}", pack.workspace_id);
    }
}
