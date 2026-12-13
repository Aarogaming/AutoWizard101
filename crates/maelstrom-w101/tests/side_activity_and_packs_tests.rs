use std::collections::BTreeMap;

use maelstrom_w101::bazaar_and_crafting_orchestrator::{
    CrafterRank, CraftingRecipe, CraftingStationKind, RecipeIngredient,
};
use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;
use maelstrom_w101::combat_turn_evaluator::{
    CombatCardCandidate, CombatTurnEvaluator, CombatantState, CounterConstraint, MagicSchool,
    SpellCardType,
};
use maelstrom_w101::gardening_session_orchestrator::{
    GardenPlant, GardeningActionProposal, PestRank, PlantGrowthStage,
};
use maelstrom_w101::minigame_domain::PetAgeBracket;
use maelstrom_w101::pet_pavilion_orchestrator::{PetSnack, PetStatType, SnackFeedingPolicy};
use maelstrom_w101::side_activity_conductor::{
    SideActivityAction, SideActivityConductor, SideActivityContext,
};
use maelstrom_w101::world_topology_pack::WorldTopologyPack;

#[test]
fn test_side_conductor_blocks_crown_prompts_harvests_elder_crops_and_preserves_pixies() {
    // 1. Crown prompt triggers immediate ESCAPE abort even outside safe hubs!
    let crown_ctx = SideActivityContext {
        is_safe_from_mobs: false,
        active_ui_prompt_text: Some("Buy Energy Elixir for 250 Crowns?".to_string()),
        ..Default::default()
    };
    let crown_dec = SideActivityConductor::evaluate(&crown_ctx);
    assert!(matches!(
        crown_dec.action,
        SideActivityAction::AbortCrownPrompt { ref dismiss_key, .. } if dismiss_key == "ESCAPE"
    ));

    // 2. Elder Couch Potato harvest (0 energy) + Pixie Rank 7 preserved!
    let mut pixie_plant = GardenPlant::new(1, "Couch Potatoes", (10.0, 10.0, 0.0));
    pixie_plant.stage = PlantGrowthStage::Young;
    pixie_plant.pest_rank = PestRank::Pixie;

    let mut elder_plant = GardenPlant::new(2, "Evil Magma Peas", (25.0, 10.0, 0.0));
    elder_plant.stage = PlantGrowthStage::Elder;

    let garden_ctx = SideActivityContext {
        is_safe_from_mobs: true,
        current_energy: 5, // Even with low energy, Elder harvest costs 0 energy!
        max_energy: 120,
        garden_plants: vec![pixie_plant.clone(), elder_plant],
        ..Default::default()
    };
    let harvest_dec = SideActivityConductor::evaluate(&garden_ctx);
    assert_eq!(
        harvest_dec.action,
        SideActivityAction::ExecuteGardenCare {
            target_zone: "HOME".to_string(),
            proposal: GardeningActionProposal::HarvestPlant {
                plant_id: 2,
                is_elder: true,
                target_pos: (25.0, 10.0, 0.0),
            },
        }
    );

    // 3. Only Pixie plant left -> Pixie is NEVER dispelled -> IdleNone!
    let pixie_only_ctx = SideActivityContext {
        current_energy: 115,
        max_energy: 120,
        garden_plants: vec![pixie_plant],
        ..Default::default()
    };
    assert_eq!(
        SideActivityConductor::evaluate(&pixie_only_ctx).action,
        SideActivityAction::IdleNone
    );
}

#[test]
fn test_side_conductor_transmutes_before_bazaar_and_gates_pet_snacks_by_authorization() {
    // 1. Missing Diamonds for recipe, but has 15 Ore + Transmute Diamond -> chooses Card Station Transmute!
    let target_recipe = CraftingRecipe {
        recipe_id: "craft.crimson_book_stand".to_string(),
        name: "Crimson Book Stand".to_string(),
        output_item: "Crimson Book Stand".to_string(),
        output_quantity: 1,
        station_required: CraftingStationKind::Equipment,
        rank_required: CrafterRank::Apprentice,
        cooldown_duration_ms: 30_000.0,
        is_transmute: false,
        reagents: vec![RecipeIngredient {
            name: "Diamond".to_string(),
            quantity: 1,
        }],
        treasure_cards: Vec::new(),
    };
    let transmute_diamond = CraftingRecipe {
        recipe_id: "transmute.diamond".to_string(),
        name: "Transmute Diamond".to_string(),
        output_item: "Diamond".to_string(),
        output_quantity: 1,
        station_required: CraftingStationKind::Card,
        rank_required: CrafterRank::Novice,
        cooldown_duration_ms: 0.0,
        is_transmute: true,
        reagents: vec![RecipeIngredient {
            name: "Ore".to_string(),
            quantity: 15,
        }],
        treasure_cards: Vec::new(),
    };
    let mut reagents = BTreeMap::new();
    reagents.insert("Ore".to_string(), 20);

    let transmute_ctx = SideActivityContext {
        crafter_rank: CrafterRank::Initiate,
        crafting_slots_ready: true,
        target_recipe: Some(target_recipe),
        known_transmutes: vec![transmute_diamond],
        reagent_inventory: reagents,
        ..Default::default()
    };
    assert_eq!(
        SideActivityConductor::evaluate(&transmute_ctx).action,
        SideActivityAction::ExecuteCardStationTransmute {
            transmute_recipe_id: "transmute.diamond".to_string(),
            output_reagent: "Diamond".to_string(),
        }
    );

    // 2. Pet Pavilion energy-cap training: unauthorized snack policy MUST NOT select any snack!
    let snacks = vec![
        PetSnack {
            id: 1,
            name: "Shanta Pudding".to_string(),
            rank: 7,
            school: MagicSchool::Fire,
            snack_class: "Dessert".to_string(),
            base_xp: 20,
            stat_boosts: vec![(PetStatType::Will, 10)],
            quantity: 5,
        },
        PetSnack {
            id: 2,
            name: "Fancy Yogurt".to_string(),
            rank: 9,
            school: MagicSchool::Fire,
            snack_class: "Dessert".to_string(),
            base_xp: 50,
            stat_boosts: vec![(PetStatType::Power, 30)],
            quantity: 5,
        },
    ];
    let unauth_pet_ctx = SideActivityContext {
        current_energy: 95,
        max_energy: 100,
        pet_training_enabled: true,
        pet_age: PetAgeBracket::Adult,
        pet_school: MagicSchool::Fire,
        favorite_snack_class: "Dessert".to_string(),
        snack_feeding_policy: SnackFeedingPolicy::default(), // authorized == false!
        available_snacks: snacks.clone(),
        ..Default::default()
    };
    match SideActivityConductor::evaluate(&unauth_pet_ctx).action {
        SideActivityAction::ExecutePetPavilionTraining {
            snack_feeding_authorized,
            selected_snack_name,
            ..
        } => {
            assert!(!snack_feeding_authorized);
            assert!(selected_snack_name.is_none());
        }
        other => panic!("Expected ExecutePetPavilionTraining, got {other:?}"),
    }

    // 3. Authorized live session (`authorized = true, allow_mega_snacks = false`): selects Rank 7 Shanta Pudding, protecting Rank 9 Fancy Yogurt!
    let auth_pet_ctx = SideActivityContext {
        snack_feeding_policy: SnackFeedingPolicy {
            authorized: true,
            max_snack_rank: 7,
            allow_mega_snacks: false,
            reserve_count: 1,
            prioritize_stat: None,
        },
        ..unauth_pet_ctx
    };
    match SideActivityConductor::evaluate(&auth_pet_ctx).action {
        SideActivityAction::ExecutePetPavilionTraining {
            snack_feeding_authorized,
            selected_snack_name,
            expected_snack_xp,
            ..
        } => {
            assert!(snack_feeding_authorized);
            assert_eq!(selected_snack_name.as_deref(), Some("Shanta Pudding"));
            assert_eq!(expected_snack_xp, 22); // 20 base + 2 Loved bonus!
        }
        other => panic!("Expected authorized ExecutePetPavilionTraining, got {other:?}"),
    }
}

#[test]
fn test_expanded_arc1_to_arc3_topology_and_combat_packs() {
    let topo = WorldTopologyPack::w101_default();
    // Verify multi-world routes across Arc 1-3 hubs & dungeons
    for (goal_target, expected_zone) in [
        ("FarmWaterworksGearLv60", "CRAB_ALLEY"),
        ("TrainGargantuanLv50", "CELESTIA_BASE_CAMP"),
        ("TrainColossalLv64", "ZAFARIA_BAOBAB"),
        ("Halfang Bristlecrown", "WINTERTUSK_SUDRILUND"),
        ("Loremaster", "THE_ATHENAEUM"),
        ("FarmDarkmoorGearLv100", "DARKMOOR"),
        ("Cronus", "TARTARUS"),
    ] {
        let anchor = topo
            .find_anchor(goal_target, None)
            .unwrap_or_else(|| panic!("Missing default anchor for {goal_target}"));
        assert_eq!(anchor.zone, expected_zone);
        let path = topo.shortest_zone_path("COMMONS", &anchor.zone, &[]);
        assert!(
            path.is_some(),
            "Expected connected topology path from COMMONS to {}",
            anchor.zone
        );
    }

    // Verify expanded CombatKnowledgePack bosses & Mass Prisms / Drains
    let combat_pack = CombatKnowledgePack::w101_default();
    let mut evaluator = CombatTurnEvaluator::new(MagicSchool::Death, 0.40);
    let mut player = CombatantState::new(4, "Player", MagicSchool::Death, 3000.0);
    let mut enemies = vec![
        CombatantState::new(0, "Luska Charmbeak", MagicSchool::Myth, 8000.0),
        CombatantState::new(1, "Sylster Glowstorm", MagicSchool::Storm, 7500.0),
    ];
    let mut hand = vec![
        CombatCardCandidate::new(
            0,
            "Deer Knight",
            MagicSchool::Death,
            5,
            SpellCardType::DamageAoE,
        )
        .with_damage(300.0),
        CombatCardCandidate::new(
            1,
            "Mass Death Prism",
            MagicSchool::Death,
            1,
            SpellCardType::TrapEnemy,
        ),
    ];
    combat_pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);

    assert!(enemies[0]
        .cheats
        .iter()
        .any(|c| c.counter_constraint == Some(CounterConstraint::ForbidTraps)));
    assert!(enemies[1]
        .cheats
        .iter()
        .any(|c| c.counter_constraint == Some(CounterConstraint::ForbidBlades)));
    assert_eq!(hand[0].drain_ratio, 0.50);
    assert_eq!(hand[1].converts_to_school, Some(MagicSchool::Life));
}

#[test]
fn test_ukp_wilt_revive_visit_clock_and_double_gardening_freeze_guards() {
    use maelstrom_w101::gardening_session_orchestrator::{
        GardenPlant, PlantGrowthStage, PlantNeed,
    };
    use maelstrom_w101::side_activity_conductor::GardenHarvestStrategy;

    let mut ukp = GardenPlant::new(1, "Ultra King Parsley", (0.0, 0.0, 0.0));
    ukp.stage = PlantGrowthStage::Mature;
    ukp.needs_bitmask = PlantNeed::Water as u8 | PlantNeed::Music as u8;

    // 1a. Mature UKP harvests first (0 energy), then when Young at >= 0.80 Elder skips needs spells.
    let pre_elder_mature = SideActivityContext {
        current_energy: 95,
        max_energy: 100,
        harvest_strategy: GardenHarvestStrategy::WiltReviveInfiniteMature,
        canary_progress_to_elder: Some(0.84),
        canary_confidence: Some(0.97),
        garden_plants: vec![ukp.clone()],
        ..Default::default()
    };
    assert!(matches!(
        SideActivityConductor::evaluate(&pre_elder_mature).action,
        SideActivityAction::ExecuteGardenCare {
            proposal: GardeningActionProposal::HarvestPlant {
                is_elder: false,
                ..
            },
            ..
        }
    ));

    let mut ukp_growing = ukp;
    ukp_growing.stage = PlantGrowthStage::Young;
    let pre_elder_ctx = SideActivityContext {
        garden_plants: vec![ukp_growing],
        ..pre_elder_mature
    };
    assert!(matches!(
        SideActivityConductor::evaluate(&pre_elder_ctx).action,
        SideActivityAction::DeferGardenVisit { .. }
    ));

    // 2. Confidence < 0.90 aborts fail-closed.
    let low_conf_ctx = SideActivityContext {
        canary_confidence: Some(0.75),
        ..pre_elder_ctx.clone()
    };
    assert!(matches!(
        SideActivityConductor::evaluate(&low_conf_ctx).action,
        SideActivityAction::AbortUnreliableGardenCanary { .. }
    ));

    // 3. Double Gardening freeze stops Home port cleanly.
    let freeze_ctx = SideActivityContext {
        freeze_for_double_gardening: true,
        ..pre_elder_ctx
    };
    assert!(matches!(
        SideActivityConductor::evaluate(&freeze_ctx).action,
        SideActivityAction::DeferGardenVisit { .. }
    ));
}
