use maelstrom_core::adapter_manifest::{
    AdapterManifest, SensorBinding, SkeletonSlotState,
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
            failed_observations: vec![],
            dependent_cards: vec!["deck.deliver".into(), "deck.open_chest".into()],
        },
    );

    let mut manifest = AdapterManifest {
        schema_version: AdapterManifest::SCHEMA_VERSION,
        game_id: "minecraft".into(),
        pack_revision: "mc-v0.1.0".into(),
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
