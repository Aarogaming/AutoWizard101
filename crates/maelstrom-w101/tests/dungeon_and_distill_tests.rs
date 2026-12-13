use maelstrom_core::goap::DeckProfileTag;
use maelstrom_w101::combat_knowledge_pack::{
    CombatKnowledgePack, DistilledEncounterObservation, ObservedCheatKind,
};
use maelstrom_w101::combat_turn_evaluator::{
    CombatCardCandidate, CombatDecision, CombatPips, CombatTurnEvaluator, CombatantState,
    CounterConstraint, MagicSchool, SpellCardType,
};
use maelstrom_w101::dungeon_instance_conductor::{
    DungeonInstanceAction, DungeonInstanceConductor, DungeonInstanceContext, DungeonWispKind,
};

#[test]
fn test_dungeon_conductor_harvests_wisps_swaps_boss_deck_and_protects_instance_progress() {
    // 1. Between floors with 55% HP and a red wisp nearby -> collects wisp instead of burning a potion!
    let wisp_ctx = DungeonInstanceContext {
        dungeon_name: "Mount Olympus".to_string(),
        current_floor_index: 1,
        total_expected_floors: 3,
        health_ratio: Some(0.55),
        mana_ratio: Some(0.80),
        potions_available: 2,
        red_wisp_nearby: Some((120.0, -45.0, 0.0)),
        ..Default::default()
    };
    let wisp_dec = DungeonInstanceConductor::evaluate(&wisp_ctx);
    assert_eq!(
        wisp_dec.action,
        DungeonInstanceAction::CollectDungeonWisp {
            kind: DungeonWispKind::Health,
            waypoint: (120.0, -45.0, 0.0),
        }
    );

    // 2. Arriving at same-school boss floor with MobAoE -> swaps to SchoolPrism before engaging!
    let boss_ctx = DungeonInstanceContext {
        dungeon_name: "Mount Olympus".to_string(),
        current_floor_index: 2,
        total_expected_floors: 3,
        is_boss_room: true,
        boss_name: Some("Apollo".to_string()),
        boss_school: Some(MagicSchool::Fire),
        wizard_school: MagicSchool::Fire,
        active_deck_tag: DeckProfileTag::MobAoE,
        health_ratio: Some(0.95),
        mana_ratio: Some(0.90),
        ..Default::default()
    };
    let boss_dec = DungeonInstanceConductor::evaluate(&boss_ctx);
    assert_eq!(
        boss_dec.action,
        DungeonInstanceAction::SwapDungeonDeck {
            from: DeckProfileTag::MobAoE,
            to: DeckProfileTag::SchoolPrism,
        }
    );

    // 3. Once SchoolPrism deck is active on boss floor -> engages boss encounter!
    let engage_ctx = DungeonInstanceContext {
        active_deck_tag: DeckProfileTag::SchoolPrism,
        ..boss_ctx
    };
    let engage_dec = DungeonInstanceConductor::evaluate(&engage_ctx);
    assert_eq!(
        engage_dec.action,
        DungeonInstanceAction::EngageFloorEncounter {
            floor_index: 2,
            is_boss_room: true,
            target_name: "Apollo".to_string(),
        }
    );
}

#[test]
fn test_dungeon_conductor_holds_encounter_pull_when_vitals_unread_but_allows_safe_actions() {
    // Default struct & omitted JSON fields deserialize as None (never 1.0).
    let default_ctx = DungeonInstanceContext::default();
    assert_eq!(default_ctx.health_ratio, None);
    assert_eq!(default_ctx.mana_ratio, None);
    let parsed: DungeonInstanceContext =
        serde_json::from_str(r#"{"dungeon_name":"Haunted Tower","total_expected_floors":2}"#)
            .expect("json");
    assert_eq!(parsed.health_ratio, None);
    assert_eq!(parsed.mana_ratio, None);
    assert_eq!(
        DungeonInstanceConductor::evaluate(&parsed).action,
        DungeonInstanceAction::AwaitVitalsEvidence
    );

    // Partial vitals (health read, mana unread) still holds encounter pull.
    let partial = DungeonInstanceContext {
        dungeon_name: "Haunted Tower".to_string(),
        current_floor_index: 0,
        total_expected_floors: 2,
        health_ratio: Some(0.95),
        mana_ratio: None,
        ..Default::default()
    };
    assert_eq!(
        DungeonInstanceConductor::evaluate(&partial).action,
        DungeonInstanceAction::AwaitVitalsEvidence
    );

    // Safe non-engagement dungeon actions (cleared floor advance, puzzle) still proceed while unread.
    let cleared = DungeonInstanceContext {
        room_cleared: true,
        ..partial.clone()
    };
    assert_eq!(
        DungeonInstanceConductor::evaluate(&cleared).action,
        DungeonInstanceAction::AdvanceToNextFloor {
            next_floor_index: 1,
        }
    );
    let puzzle = DungeonInstanceContext {
        room_puzzle_prompt: Some("Light Brazier".to_string()),
        ..partial
    };
    assert_eq!(
        DungeonInstanceConductor::evaluate(&puzzle).action,
        DungeonInstanceAction::SolveRoomPuzzle {
            prompt: "Light Brazier".to_string(),
        }
    );
}

#[test]
fn test_distilled_boss_encounter_updates_combat_knowledge_pack_and_blocks_blades() {
    let mut overlay = CombatKnowledgePack {
        pack_id: "w101.combat.distilled".to_string(),
        version: 1,
        apply_default_school_affinities: true,
        apply_pve_damage_soft_cap: false,
        school_affinities: Vec::new(),
        spell_rules: Vec::new(),
        boss_profiles: Vec::new(),
    };

    // Observe an unmapped boss ("Belloq") removing blades after a BladeSelf cast + 90% Storm immunity
    overlay.distill_encounter_observation(&DistilledEncounterObservation {
        boss_name: "Belloq".to_string(),
        active_round: Some(2),
        trigger_spell_type: Some(SpellCardType::BladeSelf),
        anomaly: ObservedCheatKind::RemovedPlayerBlades,
    });
    overlay.distill_encounter_observation(&DistilledEncounterObservation {
        boss_name: "Belloq".to_string(),
        active_round: Some(2),
        trigger_spell_type: None,
        anomaly: ObservedCheatKind::ObservedSchoolResist {
            attack_school: MagicSchool::Storm,
            resist_fraction: 0.90,
        },
    });

    let mut merged = CombatKnowledgePack::w101_default();
    merged.merge(overlay);

    let mut evaluator = CombatTurnEvaluator::new(MagicSchool::Storm, 0.25);
    let mut player = CombatantState::new(4, "Player", MagicSchool::Storm, 2200.0);
    let mut enemies = vec![CombatantState::new(
        0,
        "Belloq",
        MagicSchool::Balance,
        4500.0,
    )];
    let mut hand = vec![
        CombatCardCandidate::new(
            0,
            "Stormblade",
            MagicSchool::Storm,
            0,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.30),
        CombatCardCandidate::new(
            1,
            "Storm Prism",
            MagicSchool::Storm,
            0,
            SpellCardType::TrapEnemy,
        ),
    ];

    merged.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);

    // Verify Belloq received ForbidBlades + 90% Storm resist, so Stormblade is suppressed in favor of Storm Prism!
    assert!(enemies[0]
        .cheats
        .iter()
        .any(|c| c.counter_constraint == Some(CounterConstraint::ForbidBlades)));
    let decision = evaluator.evaluate_turn(&CombatPips::new(2, 0, 0), &hand, &player, &enemies);
    match decision {
        CombatDecision::PlayCard { spell_name, .. } => assert_eq!(
            spell_name, "Storm Prism",
            "Distilled ForbidBlades + 90% Storm resist must suppress Stormblade and pick Storm Prism"
        ),
        other => panic!("Expected PlayCard(Storm Prism), got {other:?}"),
    }
}
