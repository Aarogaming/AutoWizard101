//! Skeleton coverage over the shipped packs, and the automation it gives a new adapter: every
//! artifact a pack declares is mounted or deferred with a reason, and a new game's empty
//! skeleton is filled from what the shipped packs already mapped.

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::memory_plane::MemoryPlaneProfile;
use maelstrom_core::native_lexicon::GameLexiconPack;
use maelstrom_core::skeleton_coverage::{apply, audit, ArtifactKind, MountProposal};

const SLUGS: [&str; 3] = ["dodge", "minecraft", "w101"];

fn read(slug: &str, file: &str) -> Option<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
        .join(file);
    std::fs::read_to_string(path).ok()
}

fn shipped() -> Vec<(AdapterManifest, GameLexiconPack, Option<MemoryPlaneProfile>)> {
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
            (manifest, lexicon, profile)
        })
        .collect()
}

#[test]
fn every_shipped_artifact_is_mounted_or_deferred_with_a_reason() {
    let packs = shipped();
    let donors: Vec<&GameLexiconPack> = packs.iter().map(|(_, l, _)| l).collect();
    for (manifest, lexicon, profile) in &packs {
        let report = audit(lexicon, manifest, profile.as_ref(), &donors).expect("audit");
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
    let donors: Vec<&GameLexiconPack> = packs.iter().map(|(_, l, _)| l).collect();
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

    let report = audit(&pack, &manifest, Some(&profile), &donors).expect("audit");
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
    let again = audit(&pack, &manifest, Some(&profile), &donors).expect("re-audit");
    let open: Vec<String> = again.open().map(|g| g.key()).collect();
    assert_eq!(open, ["sensor:fishing.bite_cue"]);

    // Deferring the last one with a reason closes the pack; the audit then has nothing open.
    pack.deferred_mounts.insert(
        "sensor:fishing.bite_cue".into(),
        "audio cues have no skeleton slot yet".into(),
    );
    pack.validate().expect("valid");
    let closed = audit(&pack, &manifest, Some(&profile), &donors).expect("closed");
    assert_eq!(closed.open().count(), 0);
}

#[test]
fn a_stale_or_blank_deferral_is_refused() {
    let packs = shipped();
    let (manifest, lexicon, profile) = &packs[0];
    assert_eq!(lexicon.workspace_id, "dodge");

    let mut mounted = lexicon.clone();
    mounted
        .deferred_mounts
        .insert("control:MoveUp".into(), "already mounted".into());
    let err = audit(&mounted, manifest, profile.as_ref(), &[]).unwrap_err();
    assert!(err.contains("is mounted"), "{err}");

    let mut undeclared = lexicon.clone();
    undeclared
        .deferred_mounts
        .insert("sensor:not.declared".into(), "no such sensor".into());
    let err = audit(&undeclared, manifest, profile.as_ref(), &[]).unwrap_err();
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
