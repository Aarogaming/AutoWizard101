use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;
use maelstrom_w101::combat_turn_evaluator::{
    CombatCardCandidate, CombatPips, CombatTurnEvaluator, CombatantState, MagicSchool,
    SpellCardType,
};
use maelstrom_w101::demonstration_pack_distiller::{
    distill_demonstration, DemonstrationDistillRequest, WalkthroughSample,
};
use maelstrom_w101::navigation_conductor::{
    GuidanceTier, NavigationConductor, NavigationLegRequest, PlannedNavigationLeg,
};
use maelstrom_w101::world_topology_pack::{CorridorGrade, WorldTopologyPack};

#[test]
fn passive_pose_and_interaction_confirmed_walkthrough_distills_repeatable_tier1_corridors_and_cards(
) {
    // Passive walkthrough samples WITHOUT raw keystrokes (key == None), simulating
    // periodic DataBorrow pose observations + dialogue-opened interaction_confirmed latch!
    let req = DemonstrationDistillRequest {
        session_name: "PassiveWallaruTeach".to_string(),
        samples: vec![
            WalkthroughSample {
                timestamp_ms: 1000.0,
                zone: "WALLARU_HOPE_SPRINGS".to_string(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                yaw_rad: 0.0,
                key: None,
                release: false,
                prompt_text: None,
                is_sigil: false,
                interaction_confirmed: false,
            },
            WalkthroughSample {
                timestamp_ms: 1600.0,
                zone: "WALLARU_HOPE_SPRINGS".to_string(),
                x: 120.0,
                y: 80.0,
                z: 0.0,
                yaw_rad: 0.5,
                key: None,
                release: false,
                prompt_text: None,
                is_sigil: false,
                interaction_confirmed: false,
            },
            WalkthroughSample {
                timestamp_ms: 2200.0,
                zone: "WALLARU_HOPE_SPRINGS".to_string(),
                x: 260.0,
                y: 190.0,
                z: 0.0,
                yaw_rad: 0.5,
                key: None,
                release: false,
                prompt_text: Some("Talk to Zander".to_string()),
                is_sigil: false,
                interaction_confirmed: true,
            },
        ],
        raw_trace: None,
    };

    let overlay = WorldTopologyPack {
        pack_id: "w101.topology.passive_test".to_string(),
        version: 1,
        zones: Vec::new(),
        links: Vec::new(),
        anchors: Vec::new(),
    };
    let out = distill_demonstration(overlay, &req);
    assert_eq!(out.anchors_distilled, 1);
    assert!(!out.synthesized_cards.is_empty());

    let zander = out
        .updated_topology_pack
        .find_anchor("Zander", Some("WALLARU_HOPE_SPRINGS"))
        .expect("distilled Zander anchor");
    assert_eq!(zander.evidence_grade, CorridorGrade::Repeatable);
    assert_eq!(zander.corridor_waypoints.len(), 1);
    assert_eq!(zander.corridor_waypoints[0], (120.0, 80.0, 0.0));

    let mut merged = WorldTopologyPack::w101_default();
    merged.merge(out.updated_topology_pack);
    let leg = NavigationConductor::plan_next_leg(
        &merged,
        &NavigationLegRequest {
            current_zone: "WALLARU_HOPE_SPRINGS".to_string(),
            goal_zone: "WALLARU_HOPE_SPRINGS".to_string(),
            goal_target: "Zander".to_string(),
            quest_arrow_active: false,
            ..Default::default()
        },
    );
    match leg {
        PlannedNavigationLeg::ApproachInZoneTarget {
            guidance_tier,
            waypoints,
            ..
        } => {
            assert_eq!(guidance_tier, GuidanceTier::Tier1CertifiedCorridor);
            assert!(waypoints.contains(&(120.0, 80.0, 0.0)));
        }
        other => panic!("Expected ApproachInZoneTarget, got {other:?}"),
    }
}

#[test]
fn arc3_and_arc4_endgame_topology_routes_arcanum_to_wallaru_nightmare_and_catacombs() {
    let pack = WorldTopologyPack::w101_default();

    // 1. Arcanum World Gate -> Wallaru Hope Springs -> The Dreaming (Nightmare sigil)
    let (wallaru_hops, wallaru_cost) = pack
        .shortest_zone_path("ARCANUM", "DREAMING_NIGHTMARE", &[])
        .expect("Arcanum -> Dreaming Nightmare route");
    assert_eq!(wallaru_hops.len(), 2);
    assert_eq!(wallaru_hops[0].to_zone, "WALLARU_HOPE_SPRINGS");
    assert_eq!(wallaru_hops[1].to_zone, "DREAMING_NIGHTMARE");
    assert!(wallaru_cost <= 20.0);

    let nightmare = pack
        .find_anchor("FarmReaverGearLv170", Some("DREAMING_NIGHTMARE"))
        .expect("Nightmare sigil alias");
    assert!(nightmare.is_sigil);
    assert_eq!(nightmare.name, "Nightmare");

    // 2. Commons -> Golem Court -> Catacombs (Abandoned House / King Detritus)
    let (catacombs_hops, _) = pack
        .shortest_zone_path("COMMONS", "CATACOMBS", &[])
        .expect("Commons -> Catacombs route");
    assert_eq!(catacombs_hops.len(), 2);
    assert_eq!(catacombs_hops[0].to_zone, "GOLEM_COURT");
    assert_eq!(catacombs_hops[1].to_zone, "CATACOMBS");

    let detritus = pack
        .find_anchor("King Detritus", Some("CATACOMBS"))
        .expect("Abandoned House sigil by boss alias");
    assert!(detritus.is_sigil);
    assert_eq!(detritus.name, "Abandoned House");

    // 3. Arcanum -> Novus Conatus -> La Ville Rose (Aeon of Atavus)
    let aeon = pack
        .find_anchor("Aeon of Atavus", Some("ATAVISTIC_PLATEAU"))
        .expect("Aeon of Atavus sigil");
    assert!(aeon.is_sigil);
}

#[test]
fn arc4_endgame_combat_pack_enforces_shadow_shrike_pierce_and_endgame_boss_cheats() {
    let pack = CombatKnowledgePack::w101_default();

    // 1. Shadow Shrike provides +50% armor pierce and +10% damage aura
    let shrike = pack
        .find_spell_rule("Shadow Shrike")
        .expect("Shadow Shrike rule");
    assert!(shrike.is_aura);
    assert_eq!(shrike.pierce_override, Some(0.50));

    // Count Croakula (Wallaru Lv170 Death AoE drain) has 50% lifesteal return
    let croakula = pack
        .find_spell_rule("Count Croakula")
        .expect("Count Croakula drain rule");
    assert!((croakula.drain_ratio - 0.50).abs() < 1e-6);

    // 2. Aeon of Atavus forbids blades -> evaluator skips Fireblade and attacks directly!
    let mut evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.40);
    let mut player = CombatantState::new(4, "Wizard", MagicSchool::Fire, 9000.0);
    let mut enemies = vec![CombatantState::new(
        0,
        "Aeon of Atavus",
        MagicSchool::Balance,
        32000.0,
    )];
    let mut hand = vec![
        CombatCardCandidate::new(
            0,
            "Fireblade",
            MagicSchool::Fire,
            0,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35),
        CombatCardCandidate::new(
            1,
            "Phantasmania",
            MagicSchool::Fire,
            5,
            SpellCardType::DamageAoE,
        )
        .with_damage(950.0),
    ];
    pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);

    let dec = evaluator.evaluate_turn(&CombatPips::new(5, 1, 1), &hand, &player, &enemies);
    let debug = format!("{dec:?}");
    assert!(
        debug.contains("Phantasmania") && !debug.contains("Fireblade"),
        "expected Aeon of Atavus ForbidBlades constraint to skip Fireblade: {debug}"
    );

    // 3. Freddie Kroaker (Wallaru Nightmare) forbids healing -> skips Satyr even at low HP!
    let mut eval_fk = CombatTurnEvaluator::new(MagicSchool::Death, 0.35);
    let mut player_fk =
        CombatantState::new(4, "Necro", MagicSchool::Death, 1200.0).with_max_health(9000.0);
    let mut enemies_fk = vec![CombatantState::new(
        0,
        "Freddie Kroaker",
        MagicSchool::Death,
        18000.0,
    )];
    let mut hand_fk = vec![
        CombatCardCandidate::new(0, "Satyr", MagicSchool::Life, 4, SpellCardType::HealSelf)
            .with_heal(1100.0),
        CombatCardCandidate::new(
            1,
            "Count Croakula",
            MagicSchool::Death,
            5,
            SpellCardType::DamageAoE,
        )
        .with_damage(1050.0),
    ];
    pack.enrich_turn(&mut eval_fk, &mut player_fk, &mut enemies_fk, &mut hand_fk);
    let dec_fk =
        eval_fk.evaluate_turn(&CombatPips::new(5, 1, 1), &hand_fk, &player_fk, &enemies_fk);
    let debug_fk = format!("{dec_fk:?}");
    assert!(
        debug_fk.contains("Count Croakula") && !debug_fk.contains("Satyr"),
        "expected Freddie Kroaker ForbidHealing + Count Croakula lifesteal drain selection: {debug_fk}"
    );
}

#[test]
fn polaris_topology_and_boss_cheat_pack_covers_key_zones_and_boss_constraints() {
    let topo = WorldTopologyPack::w101_default();
    let (tayg_hops, _) = topo
        .shortest_zone_path("ARCANUM", "POLARIS_FORLORN_TAYG", &[])
        .expect("Arcanum -> Polaris Forlorn Tayg route");
    assert_eq!(tayg_hops[0].to_zone, "POLARIS_WALRUSKBERG");
    assert_eq!(tayg_hops.last().unwrap().to_zone, "POLARIS_FORLORN_TAYG");

    let baba_yaga = topo
        .find_anchor("Baba Yaga", Some("POLARIS_FORLORN_TAYG"))
        .expect("Baba Yaga sigil anchor");
    assert!(baba_yaga.is_sigil);
    assert_eq!(baba_yaga.evidence_grade, CorridorGrade::Candidate);

    let omen = topo
        .find_anchor("Omen Stribog", Some("POLARIS_RIVER_OF_FROZEN_TEARS"))
        .expect("Omen Stribog sigil anchor");
    assert!(omen.is_sigil);
    assert_eq!(omen.evidence_grade, CorridorGrade::Candidate);

    let pack = CombatKnowledgePack::w101_default();

    // Numbskull Chieftain forbids blades, traps, and heals -> evaluator picks unbuffed Attack directly.
    let mut eval_chief = CombatTurnEvaluator::new(MagicSchool::Fire, 0.40);
    let mut player_chief =
        CombatantState::new(4, "Pyro", MagicSchool::Fire, 2200.0).with_max_health(6000.0);
    let mut enemies_chief = vec![CombatantState::new(
        0,
        "Numbskull Chieftain",
        MagicSchool::Life,
        10240.0,
    )];
    let mut hand_chief = vec![
        CombatCardCandidate::new(
            0,
            "Fireblade",
            MagicSchool::Fire,
            0,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35),
        CombatCardCandidate::new(1, "Feint", MagicSchool::Death, 1, SpellCardType::TrapEnemy)
            .with_buff(0.70),
        CombatCardCandidate::new(2, "Satyr", MagicSchool::Life, 4, SpellCardType::HealSelf)
            .with_heal(1100.0),
        CombatCardCandidate::new(
            3,
            "Fire Dragon",
            MagicSchool::Fire,
            7,
            SpellCardType::DamageAoE,
        )
        .with_damage(785.0),
    ];
    pack.enrich_turn(
        &mut eval_chief,
        &mut player_chief,
        &mut enemies_chief,
        &mut hand_chief,
    );
    let dec_chief = eval_chief.evaluate_turn(
        &CombatPips::new(4, 3, 0),
        &hand_chief,
        &player_chief,
        &enemies_chief,
    );
    let debug_chief = format!("{dec_chief:?}");
    assert!(
        debug_chief.contains("Fire Dragon")
            && !debug_chief.contains("Fireblade")
            && !debug_chief.contains("Feint")
            && !debug_chief.contains("Satyr"),
        "expected Numbskull Chieftain constraints to forbid blades/traps/heals: {debug_chief}"
    );

    // Assistant Warden Porfiry forbids personal auras (Supernova) -> skips Frenzy in favor of Fire Dragon!
    let mut eval_porfiry = CombatTurnEvaluator::new(MagicSchool::Fire, 0.40);
    let mut player_porfiry =
        CombatantState::new(4, "Pyro", MagicSchool::Fire, 5500.0).with_max_health(6000.0);
    let mut enemies_porfiry = vec![CombatantState::new(
        0,
        "Assistant Warden Porfiry",
        MagicSchool::Balance,
        12400.0,
    )];
    let mut hand_porfiry = vec![
        CombatCardCandidate::new(0, "Frenzy", MagicSchool::Star, 0, SpellCardType::BladeSelf)
            .with_buff(0.40),
        CombatCardCandidate::new(
            1,
            "Fire Dragon",
            MagicSchool::Fire,
            7,
            SpellCardType::DamageAoE,
        )
        .with_damage(785.0),
    ];
    pack.enrich_turn(
        &mut eval_porfiry,
        &mut player_porfiry,
        &mut enemies_porfiry,
        &mut hand_porfiry,
    );
    let dec_porfiry = eval_porfiry.evaluate_turn(
        &CombatPips::new(4, 3, 0),
        &hand_porfiry,
        &player_porfiry,
        &enemies_porfiry,
    );
    let debug_porfiry = format!("{dec_porfiry:?}");
    assert!(
        debug_porfiry.contains("Fire Dragon") && !debug_porfiry.contains("Frenzy"),
        "expected Assistant Warden Porfiry ForbidAuras to skip Frenzy: {debug_porfiry}"
    );

    // Complete Arc 3 Mirage & Empyrea street-zone connectivity from Arcanum.
    let (mirage_hops, _) = topo
        .shortest_zone_path("ARCANUM", "MIRAGE_ISTANBOA", &[])
        .expect("Arcanum -> Mirage Istanboa route");
    assert_eq!(mirage_hops[0].to_zone, "MIRAGE_CARAVAN");
    assert_eq!(mirage_hops.last().unwrap().to_zone, "MIRAGE_ISTANBOA");

    let (empyrea_hops, _) = topo
        .shortest_zone_path("ARCANUM", "EMPYREA_NIMBUS_CITADEL", &[])
        .expect("Arcanum -> Empyrea Nimbus Citadel route");
    assert_eq!(empyrea_hops[0].to_zone, "EMPYREA_AERIAL_SHORES");
    assert_eq!(
        empyrea_hops.last().unwrap().to_zone,
        "EMPYREA_NIMBUS_CITADEL"
    );
}

#[test]
fn arc1_to_arc4_full_world_topology_connects_all_story_worlds() {
    let topo = WorldTopologyPack::w101_default();

    // Arc 2 story zone connectivity across Celestia -> Khrysalis.
    for (world_hub, final_zone) in [
        ("CELESTIA_BASE_CAMP", "CELESTIA_TRIAL_OF_THE_SPHERES"),
        ("ZAFARIA_BAOBAB", "MIRROR_LAKE"),
        ("AVALON_CALIBURN", "AVALON_KEEP_OF_GANELON"),
        ("AZTECA_ZOCALO", "AZTECA_XIBALBA"),
        ("KHRYSALIS_BASTION", "KHRYSALIS_SHADOW_PALACE"),
    ] {
        let (hops, _) = topo
            .shortest_zone_path(world_hub, final_zone, &[])
            .unwrap_or_else(|| panic!("expected path from {world_hub} to {final_zone}"));
        assert!(
            !hops.is_empty() && hops.last().unwrap().to_zone == final_zone,
            "broken Arc 2 path {world_hub} -> {final_zone}: {hops:?}"
        );
    }

    // Arc 4 story zone connectivity across Karamelle -> Wallaru.
    for (world_hub, final_zone) in [
        ("KARAMELLE_CITY", "KARAMELLE_GOBBLERTON"),
        ("KARAMELLE_SWEETZBURG", "GUTENSTADT"),
        ("LEMURIA_TELOS", "LEMURIA_HEAP"),
        ("LEMURIA_WILDLANDS", "HALL_OF_HEROES"),
        ("NOVUS_CONATUS", "NOVUS_PUERTO_NUEVO"),
        ("NOVUS_NEW_VICORGUA", "ATAVISTIC_PLATEAU"),
        ("WALLARU_HOPE_SPRINGS", "WALLARU_WARINGA_ISLAND"),
        ("WALLARU_EUCALYPTUS_HILLS", "DREAMING_NIGHTMARE"),
    ] {
        let (hops, _) = topo
            .shortest_zone_path(world_hub, final_zone, &[])
            .unwrap_or_else(|| panic!("expected path from {world_hub} to {final_zone}"));
        assert!(
            hops.len() >= 2 && hops.last().unwrap().to_zone == final_zone,
            "expected multi-zone Arc 4 path {world_hub} -> {final_zone}: {hops:?}"
        );
    }

    // Tracker lines should resolve alias strings back to canonical zone IDs across Arc 2 and Arc 4.
    assert_eq!(
        topo.resolve_zone("Trial of the Spheres"),
        "CELESTIA_TRIAL_OF_THE_SPHERES"
    );
    assert_eq!(topo.resolve_zone("Xibalba"), "AZTECA_XIBALBA");
    assert_eq!(
        topo.resolve_zone("Billabong Resort"),
        "WALLARU_BILLABONG_RESORT"
    );
}
