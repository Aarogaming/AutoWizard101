//! Integration tests for the Minigame Domain & Damage Pipeline (`minigame_domain.rs`).
//! Validates pet energy scaling, zero-waste exit logic, Silver/Cantrip chest policies,
//! and the exact Wizard101 damage stack calculation pipeline.

use maelstrom_w101::minigame_domain::*;

#[test]
fn test_pet_age_energy_scaling_and_max_xp() {
    assert_eq!(PetAgeBracket::Baby.energy_cost(), 2);
    assert_eq!(PetAgeBracket::Teen.energy_cost(), 4);
    assert_eq!(PetAgeBracket::Adult.energy_cost(), 6);
    assert_eq!(PetAgeBracket::Ancient.energy_cost(), 8);
    assert_eq!(PetAgeBracket::Epic.energy_cost(), 10);
    assert_eq!(PetAgeBracket::Mega.energy_cost(), 12);
    assert_eq!(PetAgeBracket::Ultra.energy_cost(), 14);

    // Hard cap: 4 XP standard, 8 XP during Double Pet XP
    for age in [
        PetAgeBracket::Baby,
        PetAgeBracket::Teen,
        PetAgeBracket::Adult,
        PetAgeBracket::Ancient,
        PetAgeBracket::Epic,
        PetAgeBracket::Mega,
        PetAgeBracket::Ultra,
    ] {
        assert_eq!(age.max_base_xp(false), 4);
        assert_eq!(age.max_base_xp(true), 8);
    }
}

#[test]
fn test_pet_pavilion_mini_game_tiers() {
    assert_eq!(
        PetPavilionMiniGame::DanceGame.priority_tier(),
        AutomationPriorityTier::Tier1Recommended
    );
    assert!(PetPavilionMiniGame::DanceGame.is_recommended_for_automation());

    assert_eq!(
        PetPavilionMiniGame::GobblerDrop.priority_tier(),
        AutomationPriorityTier::Tier2ViableFallback
    );
    assert!(PetPavilionMiniGame::GobblerDrop.is_recommended_for_automation());

    assert_eq!(
        PetPavilionMiniGame::MazeGame.priority_tier(),
        AutomationPriorityTier::Tier2ViableFallback
    );
    assert!(PetPavilionMiniGame::MazeGame.is_recommended_for_automation());

    assert_eq!(
        PetPavilionMiniGame::CannonGame.priority_tier(),
        AutomationPriorityTier::Tier3Constrained
    );
    assert!(!PetPavilionMiniGame::CannonGame.is_recommended_for_automation());

    assert_eq!(
        PetPavilionMiniGame::GrumpyGobblers.priority_tier(),
        AutomationPriorityTier::Tier4Deprioritized
    );

    assert_eq!(
        PetPavilionMiniGame::WayOfNinjaPig.priority_tier(),
        AutomationPriorityTier::Excluded
    );
    assert!(!PetPavilionMiniGame::WayOfNinjaPig.is_recommended_for_automation());
}

#[test]
fn test_dance_game_zero_waste_exit() {
    // 1. Promenade Win Only goal (3 rounds needed)
    match evaluate_dance_game_exit(2, PetGameGoal::PromenadeWinOnly) {
        PetGameExitDecision::ContinuePlaying { current_progress } => {
            assert!((current_progress - 2.0 / 3.0).abs() < 1e-4);
        }
        _ => panic!("Expected ContinuePlaying for 2/3 rounds"),
    }

    match evaluate_dance_game_exit(3, PetGameGoal::PromenadeWinOnly) {
        PetGameExitDecision::ExitImmediately { reason, .. } => {
            assert!(reason.contains("Pet Promenade win condition met"));
        }
        _ => panic!("Expected ExitImmediately on 3 rounds for Promenade"),
    }

    // 2. Max Pet XP goal (5 rounds needed)
    match evaluate_dance_game_exit(4, PetGameGoal::MaxPetXp) {
        PetGameExitDecision::ContinuePlaying { current_progress } => {
            assert!((current_progress - 4.0 / 5.0).abs() < 1e-4);
        }
        _ => panic!("Expected ContinuePlaying for 4/5 rounds"),
    }

    match evaluate_dance_game_exit(5, PetGameGoal::MaxPetXp) {
        PetGameExitDecision::ExitImmediately { reason, xp_awarded } => {
            assert_eq!(xp_awarded, 4);
            assert!(reason.contains("Maximum 4 XP threshold reached"));
        }
        _ => panic!("Expected ExitImmediately on 5 rounds for MaxPetXp"),
    }
}

#[test]
fn test_maze_game_zero_waste_exit() {
    // Under 70 snacks: must avoid +10s clock pickups to prevent prolonging the run
    match evaluate_maze_game_exit(55) {
        PetGameExitDecision::AvoidPickups {
            pickup_name,
            current_progress,
        } => {
            assert_eq!(pickup_name, "+10s Clock");
            assert!((current_progress - 55.0 / 70.0).abs() < 1e-4);
        }
        _ => panic!("Expected AvoidPickups under 70 snacks"),
    }

    // Exactly 70 snacks: exit immediately
    match evaluate_maze_game_exit(70) {
        PetGameExitDecision::ExitImmediately { reason, xp_awarded } => {
            assert_eq!(xp_awarded, 4);
            assert!(reason.contains("Maximum 70 snacks collected"));
        }
        _ => panic!("Expected ExitImmediately at 70 snacks"),
    }
}

#[test]
fn test_gobbler_drop_zero_waste_exit() {
    let target = 800;

    match evaluate_gobbler_drop_exit(600, target) {
        PetGameExitDecision::ContinuePlaying { current_progress } => {
            assert!((current_progress - 600.0 / 800.0).abs() < 1e-4);
        }
        _ => panic!("Expected ContinuePlaying below score target"),
    }

    match evaluate_gobbler_drop_exit(850, target) {
        PetGameExitDecision::ExitImmediately { reason, xp_awarded } => {
            assert_eq!(xp_awarded, 4);
            assert!(reason.contains("Score threshold reached"));
        }
        _ => panic!("Expected ExitImmediately above target score"),
    }
}

#[test]
fn test_silver_chest_retry_policy_and_cooldown() {
    let mut policy = SilverChestPolicy::default(); // max_retries = 2
    assert!(policy.can_retry());

    // First failure
    let cooldown_required1 = policy.record_failure();
    assert!(!cooldown_required1);
    assert!(policy.can_retry());
    assert_eq!(policy.current_attempts, 1);

    // Second failure
    let cooldown_required2 = policy.record_failure();
    assert!(cooldown_required2);
    assert!(!policy.can_retry());
    assert_eq!(policy.current_attempts, 2);
}

#[test]
fn test_cantrip_chest_solo_vs_multi_player_check() {
    let solo_chest = CantripChestType::Solo;
    assert!(solo_chest.can_attempt(0));
    assert!(solo_chest.can_attempt(3));

    let three_lock = CantripChestType::ThreeLock {
        required_wizards: 3,
    };
    // Only player present: 0 nearby players -> 1 wizard < 3 -> False
    assert!(!three_lock.can_attempt(0));
    // 1 nearby player -> 2 wizards < 3 -> False
    assert!(!three_lock.can_attempt(1));
    // 2 nearby players -> 3 wizards >= 3 -> True
    assert!(three_lock.can_attempt(2));
    assert!(three_lock.can_attempt(5));
}

#[test]
fn test_exact_damage_calculation_pipeline() {
    let mut inputs = DamagePipelineInputs::new(895.0); // Efreet
    inputs.enchant_damage = 300.0; // Colossal -> Base+Enchant = 1195
    inputs.gear_damage_percent = 0.50; // +50% gear -> 1195 * 1.5 = 1792.5 -> floor = 1792
    inputs.flat_damage = 35.0; // Flat damage -> 1792 + 35 = 1827
    inputs.aura_multiplier = 0.20; // +20% Galvanic/Furnace Aura -> 1827 * 1.20 = 2192.4
    inputs.charms_lifo = vec![0.35, 0.45]; // Fireblade (+35%), Sharpened Fireblade (+45%) -> 2192.4 * 1.35 * 1.45 = 4291.629
    inputs.global_bubble_multiplier = 0.25; // Wyldfire (+25%) -> 4291.629 * 1.25 = 5364.53625
    inputs.wards_lifo = vec![0.70, 0.80]; // Feint (+70%), Potent Feint (+80%) -> 5364.53625 * 1.70 * 1.80 = 16415.48
    inputs.critical_multiplier = 2.0; // Critical strike -> 16415.48 * 2.0 = 32830.96
    inputs.enemy_resist = 0.40; // 40% resist
    inputs.player_pierce = 0.25; // 25% pierce -> effective resist = 15% -> 85% passed -> 32830.96 * 0.85 = 27906.316 -> round = 27906

    let damage = calculate_pipeline_damage(&inputs);
    assert_eq!(damage, 27906);

    // Negative case: 0 base damage
    let zero_inputs = DamagePipelineInputs::new(0.0);
    assert_eq!(calculate_pipeline_damage(&zero_inputs), 0);
}

#[test]
fn test_damage_pipeline_enemy_boost_amplification() {
    let mut inputs = DamagePipelineInputs::new(500.0);
    inputs.enemy_resist = -0.30; // Natural 30% elemental boost against target school
    inputs.player_pierce = 0.15; // Pierce should not amplify boost beyond 30%

    // 500 * (1.0 - (-0.30)) = 500 * 1.30 = 650
    let damage = calculate_pipeline_damage(&inputs);
    assert_eq!(
        damage, 650,
        "Negative resistance (enemy boost) must amplify incoming spell damage"
    );
}

#[test]
fn test_pierce_never_turns_positive_resist_into_a_boost() {
    // Pierce larger than the resist floors the effective resist at 0: no boost is created.
    let mut over_pierced = DamagePipelineInputs::new(500.0);
    over_pierced.enemy_resist = 0.20;
    over_pierced.player_pierce = 0.50;
    assert_eq!(calculate_pipeline_damage(&over_pierced), 500);

    // Pierce equal to the resist cancels it exactly.
    let mut cancelled = DamagePipelineInputs::new(500.0);
    cancelled.enemy_resist = 0.40;
    cancelled.player_pierce = 0.40;
    assert_eq!(calculate_pipeline_damage(&cancelled), 500);

    // Resist of 100% or more passes nothing through (the factor is floored at 0).
    let mut immune = DamagePipelineInputs::new(500.0);
    immune.enemy_resist = 1.5;
    assert_eq!(calculate_pipeline_damage(&immune), 0);
}

#[test]
fn test_charm_and_ward_order_does_not_change_damage_today() {
    // The `*_lifo` names promise a stack order, but every factor is multiplied in and multiplication
    // commutes, so the order has no effect in this implementation. If real LIFO behaviour is ever
    // added (the game's own order has not been observed), this test must change deliberately.
    let damage = |charms: Vec<f64>, wards: Vec<f64>| {
        let mut inputs = DamagePipelineInputs::new(895.0);
        inputs.charms_lifo = charms;
        inputs.wards_lifo = wards;
        calculate_pipeline_damage(&inputs)
    };
    assert_eq!(
        damage(vec![0.35, 0.45], vec![]),
        damage(vec![0.45, 0.35], vec![])
    );
    assert_eq!(
        damage(vec![], vec![0.70, 0.80]),
        damage(vec![], vec![0.80, 0.70])
    );
}

#[test]
fn test_gobbler_drop_exits_exactly_at_the_target_and_for_a_zero_target() {
    // The comparison is inclusive: reaching the target exactly is enough.
    match evaluate_gobbler_drop_exit(800, 800) {
        PetGameExitDecision::ExitImmediately { xp_awarded, .. } => assert_eq!(xp_awarded, 4),
        other => panic!("Expected ExitImmediately at exactly the target, got {other:?}"),
    }
    // One point short keeps playing, with progress strictly below 1.
    match evaluate_gobbler_drop_exit(799, 800) {
        PetGameExitDecision::ContinuePlaying { current_progress } => {
            assert!(current_progress < 1.0);
            assert!((current_progress - 799.0 / 800.0).abs() < 1e-9);
        }
        other => panic!("Expected ContinuePlaying one point short, got {other:?}"),
    }
    // A zero target is already met by any score, so the evaluator exits at once (and still claims 4 XP).
    assert!(matches!(
        evaluate_gobbler_drop_exit(0, 0),
        PetGameExitDecision::ExitImmediately { xp_awarded: 4, .. }
    ));
}

#[test]
fn test_zero_waste_exits_are_thresholds_not_exact_matches() {
    // Maze: 69 snacks keeps avoiding clocks; 70 and anything above exit.
    assert!(matches!(
        evaluate_maze_game_exit(69),
        PetGameExitDecision::AvoidPickups { .. }
    ));
    assert!(matches!(
        evaluate_maze_game_exit(71),
        PetGameExitDecision::ExitImmediately { xp_awarded: 4, .. }
    ));
    // Dance: more rounds than the threshold still exit.
    assert!(matches!(
        evaluate_dance_game_exit(6, PetGameGoal::MaxPetXp),
        PetGameExitDecision::ExitImmediately { xp_awarded: 4, .. }
    ));
    assert!(matches!(
        evaluate_dance_game_exit(4, PetGameGoal::PromenadeWinOnly),
        PetGameExitDecision::ExitImmediately { .. }
    ));
    // No rounds won yet: no progress.
    match evaluate_dance_game_exit(0, PetGameGoal::MaxPetXp) {
        PetGameExitDecision::ContinuePlaying { current_progress } => {
            assert!(current_progress.abs() < 1e-12)
        }
        other => panic!("Expected ContinuePlaying at 0 rounds, got {other:?}"),
    }
}

#[test]
fn test_input_modalities_follow_the_official_guide_controls() {
    // The official player guide lists arrow keys for the dance and drop games and arrow keys plus the mouse
    // for the maze; no pet game is documented as using WASD.
    for game in [
        PetPavilionMiniGame::DanceGame,
        PetPavilionMiniGame::GobblerDrop,
        PetPavilionMiniGame::MazeGame,
    ] {
        assert!(!game.input_modality().contains("WASD"), "{game:?}");
    }
    assert!(PetPavilionMiniGame::MazeGame
        .input_modality()
        .contains("Mouse"));
    assert!(PetPavilionMiniGame::DanceGame
        .input_modality()
        .contains("ArrowKeys"));
}

#[test]
fn test_silver_chest_policy_cap_is_a_total_attempt_count() {
    // `max_retries` is exhausted by that many failures, so the default of 2 allows two attempts in total.
    let mut policy = SilverChestPolicy::new(3, 60);
    assert_eq!(policy.cooldown_ttl_seconds, 60);
    assert!(!policy.record_failure());
    assert!(!policy.record_failure());
    assert!(
        policy.record_failure(),
        "the third failure exhausts a cap of 3"
    );
    // Failures past the cap keep reporting exhaustion and keep counting.
    assert!(policy.record_failure());
    assert_eq!(policy.current_attempts, 4);
    // A cap of 0 never allows an attempt.
    assert!(!SilverChestPolicy::new(0, 60).can_retry());
}

#[test]
fn test_catch_a_key_falling_object_solver_behavior() {
    let basket_x = 0.50;
    let basket_half_width = 0.08;

    // 1. Key falling on the left -> MoveLeft
    let items_left = vec![CatchAKeyFallingItem {
        kind: CatchAKeyItemKind::SkeletonKey { rank: 1 },
        x: 0.25,
        y: 0.80,
        speed_y: 0.05,
    }];
    assert_eq!(
        solve_catch_a_key_step(basket_x, &items_left, basket_half_width),
        CatchAKeyAction::MoveLeft
    );

    // 2. Key falling on the right -> MoveRight
    let items_right = vec![CatchAKeyFallingItem {
        kind: CatchAKeyItemKind::SkeletonKey { rank: 2 },
        x: 0.75,
        y: 0.80,
        speed_y: 0.05,
    }];
    assert_eq!(
        solve_catch_a_key_step(basket_x, &items_right, basket_half_width),
        CatchAKeyAction::MoveRight
    );

    // 3. Key centered in basket -> Stay
    let items_center = vec![CatchAKeyFallingItem {
        kind: CatchAKeyItemKind::SkeletonKey { rank: 3 },
        x: 0.51,
        y: 0.90,
        speed_y: 0.05,
    }];
    assert_eq!(
        solve_catch_a_key_step(basket_x, &items_center, basket_half_width),
        CatchAKeyAction::Stay
    );

    // 4. Bomb threat falling directly towards basket -> Dodge away!
    let items_bomb = vec![
        CatchAKeyFallingItem {
            kind: CatchAKeyItemKind::Bomb,
            x: 0.52,
            y: 0.75,
            speed_y: 0.05,
        },
        CatchAKeyFallingItem {
            kind: CatchAKeyItemKind::SkeletonKey { rank: 1 },
            x: 0.20,
            y: 0.30,
            speed_y: 0.05,
        },
    ];
    let dodge_action = solve_catch_a_key_step(basket_x, &items_bomb, basket_half_width);
    assert_eq!(
        dodge_action,
        CatchAKeyAction::MoveLeft,
        "Must dodge left away from bomb at x=0.52"
    );
}

#[test]
fn test_lava_lock_circuit_acceleration() {
    let mut state = LavaLockState::new();
    assert!(!state.can_accelerate_flow());

    state.is_circuit_complete = true;
    assert!(
        state.can_accelerate_flow(),
        "VK_SPACE acceleration unlocked upon circuit completion"
    );
}

#[test]
fn test_picture_puzzle_swap_solver() {
    // 3x3 puzzle with two scrambled tiles: 0, 2, 1, 3, 4, 5, 6, 7, 8
    let tiles = vec![0, 2, 1, 3, 4, 5, 6, 7, 8];
    let state = PicturePuzzleState::new(3, 3, tiles);
    assert!(!state.is_solved());

    let action = state.solve_next_swap().expect("Must have swap action");
    assert_eq!(action.slot_a, 1);
    assert_eq!(action.slot_b, 2);

    // Solved puzzle
    let solved_tiles = vec![0, 1, 2, 3, 4, 5, 6, 7, 8];
    let solved_state = PicturePuzzleState::new(3, 3, solved_tiles);
    assert!(solved_state.is_solved());
    assert_eq!(solved_state.solve_next_swap(), None);
}

#[test]
fn test_pet_kiosk_config_dynamic_cost_resolution() {
    let unobserved_kiosk = PetKioskConfig::new();
    // When unobserved, falls back to age bracket table
    assert_eq!(unobserved_kiosk.resolve_energy_cost(PetAgeBracket::Baby), 2);
    assert_eq!(
        unobserved_kiosk.resolve_energy_cost(PetAgeBracket::Adult),
        6
    );
    assert_eq!(
        unobserved_kiosk.resolve_energy_cost(PetAgeBracket::Mega),
        12
    );

    // When observed from UI control node txtEnergyCost (e.g. member benefit half-cost = 3)
    let observed_kiosk = PetKioskConfig::from_observed_cost(3);
    assert_eq!(observed_kiosk.resolve_energy_cost(PetAgeBracket::Adult), 3);
    assert_eq!(observed_kiosk.resolve_energy_cost(PetAgeBracket::Mega), 3);
}

#[test]
fn test_minigame_score_xor_deobfuscation_roundtrip() {
    // 0x54545454 is the initial memory canary across all minigame DLLs (MG_CatchAKey, MG_LavaLock, etc.)
    assert_eq!(decode_minigame_score(MINIGAME_SCORE_XOR_MASK), 0);
    assert_eq!(encode_minigame_score(0), MINIGAME_SCORE_XOR_MASK);

    let test_scores = [0, 1, 10, 42, 100, 500, 1337, 25000, 999999, 10_000_000];
    for &score in &test_scores {
        let encoded = encode_minigame_score(score);
        let decoded = decode_minigame_score(encoded);
        assert_eq!(decoded, score, "Score {} failed XOR roundtrip", score);
    }
}

#[test]
fn test_dueling_diego_actions_and_state() {
    // Grounded in MG_Dueling_Diego.dll MiniGameTest::vfunction4 (0x18000a480) & vfunction3 (0x18000a240)
    let left = DuelingDiegoAction::MoveLeft;
    let right = DuelingDiegoAction::MoveRight;
    let jump = DuelingDiegoAction::Jump;
    let high_slash = DuelingDiegoAction::HighSlash;
    let mid_thrust = DuelingDiegoAction::MidThrust;
    let low_slash = DuelingDiegoAction::LowSlash;

    assert_eq!(left.virtual_key_code(), Some(0x25)); // VK_LEFT
    assert_eq!(right.virtual_key_code(), Some(0x27)); // VK_RIGHT
    assert_eq!(jump.virtual_key_code(), Some(0x20)); // VK_SPACE
    assert_eq!(high_slash.virtual_key_code(), Some(0x41)); // 'A'
    assert_eq!(mid_thrust.virtual_key_code(), Some(0x44)); // 'D'
    assert_eq!(low_slash.virtual_key_code(), Some(0x53)); // 'S'

    let mut state = DuelingDiegoState::new();
    assert_eq!(state.move_direction, 0);
    assert!(!state.is_jumping);
    assert_eq!(state.score, 0);

    state.apply_action(DuelingDiegoAction::MoveRight);
    assert_eq!(state.move_direction, 1);
    state.apply_action(DuelingDiegoAction::Jump);
    assert!(state.is_jumping);
    state.apply_action(DuelingDiegoAction::HaltMovement);
    assert_eq!(state.move_direction, 0);

    state.update_score(1500);
    assert_eq!(state.score, 1500);
    assert_eq!(decode_minigame_score(state.obfuscated_score), 1500);
}

#[test]
fn test_choo_choo_zoo_state_and_speed_toggle() {
    // Grounded in MG_ChooChooZoo.dll MiniGameTest::vfunction4 (0x1800042e0)
    let mut state = ChooChooZooState::new();
    assert!(!state.speed_switch_active);
    assert_eq!(state.score, 0);

    // VK_SPACE keyup 0x101 toggles SpeedSwitchToggle.wav
    state.toggle_speed_switch();
    assert!(state.speed_switch_active);
    state.toggle_speed_switch();
    assert!(!state.speed_switch_active);

    state.update_score(2400);
    assert_eq!(state.score, 2400);
    assert_eq!(decode_minigame_score(state.obfuscated_score), 2400);
}

#[test]
fn test_hot_shots_aim_and_fire_state() {
    // Grounded in MG_HotShots.dll HotShot::vfunction3 (0x180007ce0)
    let mut state = HotShotsState::new();
    assert_eq!(state.aim_coordinates, (0.0, 0.0));
    assert!(!state.projectile_in_flight);

    // WM_LBUTTONDOWN sets aim, WM_LBUTTONUP fires projectile
    state.set_aim(400.0, 300.0);
    assert_eq!(state.aim_coordinates, (400.0, 300.0));
    state.fire_projectile();
    assert!(state.projectile_in_flight);

    state.update_score(3600);
    assert_eq!(state.score, 3600);
    assert_eq!(decode_minigame_score(state.obfuscated_score), 3600);
}

#[test]
fn test_installed_minigame_dll_coverage() {
    // Grounded in DECOMPILE-AUDIT-01.md §4.1: all 10 installed MG_*.dll DLLs covered
    assert!(FairegroundsMiniGame::DuelingDiego.refills_mana_and_potions_on_exit());
    assert!(FairegroundsMiniGame::HotShots.refills_mana_and_potions_on_exit());
    assert!(PetPavilionMiniGame::ChooChooZoo.is_recommended_for_automation());
    assert_eq!(
        PetPavilionMiniGame::ChooChooZoo.priority_tier(),
        AutomationPriorityTier::Tier2ViableFallback
    );
}

#[test]
fn silver_chest_policy_defaults_come_from_the_pack() {
    use maelstrom_w101::minigame_domain::PACK_CHEST_CATALOG;
    let pack = SilverChestPolicy::from_pack_policy(PACK_CHEST_CATALOG).expect("pack");
    assert_eq!(SilverChestPolicy::default(), pack);
    assert_eq!((pack.max_retries, pack.cooldown_ttl_seconds), (2, 300));
    for bad in [
        r#"{ "silver_chest_policy": { "max_retries": 2 } }"#,
        r#"{ "silver_chest_policy": { "max_retries": 1.5, "cooldown_ms": 1000 } }"#,
        r#"{ "silver_chest_policy": { "max_retries": -1, "cooldown_ms": 1000 } }"#,
    ] {
        assert!(SilverChestPolicy::from_pack_policy(bad).is_err(), "{bad}");
    }
}
