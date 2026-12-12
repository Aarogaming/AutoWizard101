//! `card_router`: pack card bindings route rung-program cards to manifest functions, every
//! program coil needs an entry, and unbound coils are reported, never routed.

use std::collections::BTreeMap;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::card_router::{check_bindings, CardBindingSpec, PackCardRouter};
use maelstrom_core::native_lexicon::GameLexiconPack;
use maelstrom_core::policy_tables::policy_tags;
use maelstrom_core::tag_db::TagDatabase;

fn pack_dir(slug: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
}

fn lexicon(slug: &str) -> GameLexiconPack {
    let raw = std::fs::read_to_string(pack_dir(slug).join("lexicon.json")).expect("lexicon");
    GameLexiconPack::from_json(&raw).expect("pack")
}

fn policy(slug: &str, pack: &GameLexiconPack) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for p in &pack.policy_mounts {
        let text = std::fs::read_to_string(pack_dir(slug).join(&p.source)).expect("source");
        out.extend(policy_tags(p, &serde_json::from_str(&text).expect("json")).expect("policy"));
    }
    out
}

fn db(tags: Vec<(String, f64)>) -> TagDatabase {
    let mut db = TagDatabase::new();
    db.sync_skeleton_tags(tags);
    db
}

#[test]
fn every_pack_binds_every_coil_and_its_functions_exist_in_its_manifest() {
    for slug in ["w101", "minecraft", "dodge"] {
        let pack = lexicon(slug);
        let manifest: AdapterManifest = serde_json::from_str(
            &std::fs::read_to_string(pack_dir(slug).join("manifest.json")).expect("manifest"),
        )
        .expect("manifest json");
        pack.validate_against_manifest(&manifest).expect(slug);
        let router = PackCardRouter::new(&pack.rung_programs, pack.card_bindings.clone())
            .unwrap_or_else(|e| panic!("{slug}: {e}"));
        assert!(!router.bound_functions().is_empty(), "{slug} binds nothing");
    }
}

#[test]
fn dodge_routes_the_evade_card_to_its_move_function_and_holds_unbound() {
    let pack = lexicon("dodge");
    let mut router = PackCardRouter::new(&pack.rung_programs, pack.card_bindings).expect("router");
    let lane = "/world/arena_2d/hazards#obs.hazard.lane_offset";
    let left = router.scan(&db(vec![(lane.into(), -1.0)]), 16.0);
    assert_eq!(left.routed.len(), 1, "{left:?}");
    assert_eq!(left.routed[0].function, "MoveRight");
    assert!(left.unbound.is_empty());
    let centred = router.scan(&db(vec![(lane.into(), 0.0)]), 16.0);
    assert!(centred.routed.is_empty(), "{centred:?}");
    assert_eq!(centred.unbound.len(), 1);
    assert_eq!(centred.unbound[0].request.card_id, "hold_position");
    // No reading: nothing at all.
    let blind = router.scan(&db(Vec::new()), 16.0);
    assert!(
        blind.routed.is_empty() && blind.unbound.is_empty(),
        "{blind:?}"
    );
}

#[test]
fn w101_routes_fishing_heal_and_flee_and_leaves_the_bazaar_unbound() {
    let pack = lexicon("w101");
    let policy = policy("w101", &pack);
    let mut router = PackCardRouter::new(&pack.rung_programs, pack.card_bindings).expect("router");
    let mut tags = policy.clone();
    tags.push(("/ui/hud/resources/energy#obs.res.amount".into(), 1_000.0));
    tags.push((
        "/ui/hud/resources/currency#obs.res.amount".into(),
        1_000_000.0,
    ));
    tags.push(("/ui/hud/health#obs.vital.health_ratio".into(), 0.10));
    tags.push((
        "/ui/arena/action_points#obs.arena.action_points".into(),
        5.0,
    ));
    let out = router.scan(&db(tags), 16.0);
    assert!(
        out.routed
            .iter()
            .any(|c| c.request.coil_tag == "card.fishing.spend" && c.function == "CastOrCatch"),
        "{out:?}"
    );
    let routed = |coil: &str, function: &str| {
        out.routed
            .iter()
            .any(|c| c.request.coil_tag == coil && c.function == function)
    };
    assert!(routed("card.combat.heal", "CastSpellCard"), "{out:?}");
    assert!(routed("card.combat.exit", "FleeDuel"), "{out:?}");
    assert!(routed("card.recover_health", "UsePotion"), "{out:?}");
    // Keep-out controls stay unbound even with gold far above the reserve.
    assert!(
        out.unbound
            .iter()
            .any(|c| c.request.coil_tag == "card.bazaar.spend" && !c.reason.is_empty()),
        "{out:?}"
    );
    assert!(out
        .routed
        .iter()
        .all(|c| !c.request.coil_tag.starts_with("card.bazaar")));
}

#[test]
fn missing_stale_and_malformed_bindings_are_errors() {
    let pack = lexicon("dodge");
    let programs: Vec<_> = pack
        .rung_programs
        .iter()
        .map(|u| u.build().expect("build"))
        .collect();
    let mut missing = pack.card_bindings.clone();
    missing.remove("card.dodge.hold");
    assert!(check_bindings(&programs, &missing).is_err());

    let mut stale = pack.card_bindings.clone();
    stale.insert(
        "card.dodge.jump".into(),
        CardBindingSpec {
            function: Some("MoveUp".into()),
            unbound: None,
        },
    );
    assert!(check_bindings(&programs, &stale).is_err());

    let mut both = pack.card_bindings.clone();
    both.insert(
        "card.dodge.hold".into(),
        CardBindingSpec {
            function: Some("MoveUp".into()),
            unbound: Some("why".into()),
        },
    );
    assert!(check_bindings(&programs, &both).is_err());

    let mut neither: BTreeMap<String, CardBindingSpec> = pack.card_bindings.clone();
    neither.insert(
        "card.dodge.hold".into(),
        CardBindingSpec {
            function: None,
            unbound: Some("  ".into()),
        },
    );
    assert!(check_bindings(&programs, &neither).is_err());
}

#[test]
fn a_bound_function_the_manifest_lacks_fails_the_manifest_check() {
    let mut pack = lexicon("dodge");
    let manifest: AdapterManifest = serde_json::from_str(
        &std::fs::read_to_string(pack_dir("dodge").join("manifest.json")).expect("manifest"),
    )
    .expect("manifest json");
    pack.card_bindings.insert(
        "card.dodge.move_left".into(),
        CardBindingSpec {
            function: Some("Teleport".into()),
            unbound: None,
        },
    );
    assert!(pack.validate_against_manifest(&manifest).is_err());
}

#[test]
fn unfed_inputs_names_skeleton_inputs_no_sensor_or_process_mount_writes() {
    let pack = lexicon("w101");
    let exit = maelstrom_core::rung_library::instantiate(
        "vitals_exit",
        &[("domain".to_string(), "combat".to_string())]
            .into_iter()
            .collect(),
    )
    .expect("vitals_exit");
    // Health has a sensor-backed surface mount; the policy floor is not a skeleton input.
    assert!(maelstrom_core::rung_library::unfed_inputs(&exit, &pack).is_empty());
    let turn = maelstrom_core::rung_library::instantiate(
        "turn_priority",
        &[("domain".to_string(), "combat".to_string())]
            .into_iter()
            .collect(),
    )
    .expect("turn_priority");
    // Pips come from the UI-tree hook sensor.
    assert!(maelstrom_core::rung_library::unfed_inputs(&turn, &pack).is_empty());
    let goal = maelstrom_core::rung_library::instantiate(
        "goal_count_exit",
        &[("domain".to_string(), "pet_dance".to_string())]
            .into_iter()
            .collect(),
    )
    .expect("goal_count_exit");
    // The round result has its hook sensor too.
    assert!(maelstrom_core::rung_library::unfed_inputs(&goal, &pack).is_empty());
    // Dodge declares no sensor for its hazard lane: that input is unfed.
    let evade = maelstrom_core::rung_library::instantiate(
        "evade_lane",
        &[("domain".to_string(), "dodge".to_string())]
            .into_iter()
            .collect(),
    )
    .expect("evade_lane");
    assert_eq!(
        maelstrom_core::rung_library::unfed_inputs(&evade, &lexicon("dodge")),
        vec!["/world/arena_2d/hazards#obs.hazard.lane_offset".to_string()]
    );
}
