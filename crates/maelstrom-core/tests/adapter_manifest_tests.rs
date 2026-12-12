use maelstrom_core::adapter_manifest::{
    AdapterManifest, ReversibilityTier, SensorBinding, SkeletonSlotState,
};
use maelstrom_core::mimicry::{BindingStatus, BindingTrigger};
use maelstrom_core::ontology::ProvenanceOrigin;
use std::collections::BTreeMap;

#[test]
fn test_adapter_manifest_json_roundtrip_and_strict_rejection() {
    let raw = r#"{
        "schema_version": 1,
        "game_id": "minecraft",
        "pack_revision": "mc-v0.1.0",
        "inherits_skills": ["skill.locomotion.wasd3d", "skill.hud.bar_gauges"],
        "provides_data": {
            "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hud.hearts", "orientation": "horizontal" },
            "hud.prompt_text": { "kind": "ocr_region", "roi_key": "hud.actionbar" }
        },
        "requires_functions": {
            "MoveForward": {
                "trigger": { "Key": 87 },
                "revision": 1,
                "status": "Verified",
                "provenance": "ManualSeed",
                "dependent_cards": ["card.approach"]
            }
        },
        "skeleton_slots": {}
    }"#;

    let manifest = AdapterManifest::from_json(raw).expect("valid v0 manifest");
    assert_eq!(manifest.game_id, "minecraft");
    assert_eq!(manifest.inherits_skills.len(), 2);
    assert!(matches!(
        manifest.provides_data.get("vital.health_ratio"),
        Some(SensorBinding::BarGauge { .. })
    ));

    // Unknown field must fail closed (deny_unknown_fields)
    let bad = r#"{ "schema_version": 1, "game_id": "mc", "pack_revision": "1", "bogus": true }"#;
    assert!(AdapterManifest::from_json(bad).is_err());

    // Invalid uppercase game_id must fail closed
    let bad_id = r#"{ "schema_version": 1, "game_id": "Minecraft!", "pack_revision": "1" }"#;
    assert!(AdapterManifest::from_json(bad_id).is_err());
}

#[test]
fn test_adapter_manifest_skeleton_promotion_and_lkg_rollback() {
    let mut slots = BTreeMap::new();
    slots.insert(
        "Interact".to_string(),
        SkeletonSlotState {
            slot_kind: "control_binding".into(),
            status: BindingStatus::Candidate,
            active_revision: 1,
            last_known_good_revision: None,
            active_trigger: Some(BindingTrigger::MouseButton(2)),
            last_known_good_trigger: None,
            provenance: ProvenanceOrigin::EmpiricalLiveObservation,
            reversibility: ReversibilityTier::Reversible,
            failed_observations: vec![],
            dependent_cards: vec!["deck.deliver".into(), "deck.open_chest".into()],
        },
    );

    let mut manifest = AdapterManifest {
        schema_version: AdapterManifest::SCHEMA_VERSION,
        game_id: "minecraft".into(),
        pack_revision: "mc-v0.1.0".into(),
        archetype: Some("3d-action".into()),
        engine_compat: Some("0.1.0".into()),
        game_build_fingerprint: Some("auto".into()),
        default_reversibility: ReversibilityTier::Reversible,
        keep_out_semantics: vec!["delete".into(), "purchase".into()],
        inherits_skills: vec!["skill.locomotion.wasd3d".into()],
        provides_data: BTreeMap::new(),
        requires_functions: BTreeMap::new(),
        skeleton_slots: slots,
    };

    assert!(manifest.promote_skeleton_slot("Interact"));
    assert_eq!(
        manifest.requires_functions["Interact"].trigger,
        BindingTrigger::MouseButton(2)
    );

    // Propose broken rev-2 after scale/keymap drift, then roll back
    let slot = manifest.skeleton_slots.get_mut("Interact").unwrap();
    slot.active_revision = 2;
    slot.active_trigger = Some(BindingTrigger::Key(0x46));
    slot.status = BindingStatus::Candidate;

    let (restored, deps) = manifest
        .rollback_skeleton_slot("Interact", "no-ui-change-after-scale", 55_000)
        .expect("rollback should succeed");
    assert_eq!(restored, Some(1));
    assert_eq!(deps, vec!["deck.deliver", "deck.open_chest"]);
    assert_eq!(
        manifest.requires_functions["Interact"].trigger,
        BindingTrigger::MouseButton(2)
    );
    assert_eq!(
        manifest.skeleton_slots["Interact"].failed_observations.len(),
        1
    );
}

#[test]
fn test_five_block_manifest_reversibility_and_unbound_slots_parity() {
    let mc_raw = include_str!("../../../games/minecraft/manifest.json");
    let mc = AdapterManifest::from_json(mc_raw).expect("games/minecraft/manifest.json must parse");
    assert_eq!(mc.archetype.as_deref(), Some("3d-action"));
    assert_eq!(mc.engine_compat.as_deref(), Some("0.1.0"));
    assert_eq!(mc.default_reversibility, ReversibilityTier::Reversible);
    assert!(mc.keep_out_semantics.contains(&"delete".to_string()));

    let unbound_raw = r#"{
        "schema_version": 1,
        "game_id": "skyrim-se",
        "pack_revision": "skyrim-v0.1.0",
        "archetype": "3d-action",
        "default_reversibility": "Costly",
        "keep_out_semantics": ["delete", "overwrite_save"],
        "provides_data": {
            "vital.health_ratio": {
                "kind": "bar_gauge",
                "roi_key": "hud.health",
                "orientation": "horizontal",
                "phases": ["roam", "combat"]
            }
        },
        "skeleton_slots": {
            "DropItem": {
                "slot_kind": "control_binding",
                "status": "Unbound",
                "active_revision": 1,
                "provenance": "ManualSeed",
                "reversibility": "Irreversible"
            },
            "QuickSave": {
                "slot_kind": "control_binding",
                "status": "Provisional",
                "active_revision": 1,
                "provenance": "EmpiricalLiveObservation"
            }
        }
    }"#;
    let parsed = AdapterManifest::from_json(unbound_raw).expect("5-block manifest must parse");
    assert_eq!(parsed.default_reversibility, ReversibilityTier::Costly);
    assert_eq!(parsed.skeleton_slots["DropItem"].status, BindingStatus::Unbound);
    assert_eq!(parsed.skeleton_slots["DropItem"].reversibility, ReversibilityTier::Irreversible);
    assert_eq!(parsed.skeleton_slots["QuickSave"].status, BindingStatus::Provisional);

    let bad_arch = r#"{
        "schema_version": 1,
        "game_id": "bad",
        "pack_revision": "1",
        "archetype": "invalid-genre"
    }"#;
    assert!(AdapterManifest::from_json(bad_arch).is_err());
}
