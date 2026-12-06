//! Integration tests for the Combat Turn Evaluator Engine (`combat_turn_evaluator.rs`).
//! Validates pip calculations (regular vs. power pips), blade/trap multiplier damage calculations,
//! lethal kill threshold priority, AoE preference in multi-mob encounters, and critical health healing.

use maelstrom_w101::combat_turn_evaluator::*;

#[test]
fn observed_heal_needs_a_verified_zero_cost_to_ignore_overheal() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let observed = CombatCardCandidate::from_unpriced_observation(
        0,
        "Heal",
        MagicSchool::Life,
        SpellCardType::HealSelf,
    )
    .with_heal(860.0);
    let free = CombatCardCandidate::new(0, "Heal", MagicSchool::Life, 0, SpellCardType::HealSelf)
        .with_heal(860.0);
    let enemies = [CombatantState::new(0, "Enemy", MagicSchool::Ice, 3730.0)];
    let decision = |card, health| {
        let player =
            CombatantState::new(4, "Wizard", MagicSchool::Fire, health).with_max_health(5034.0);
        evaluator.evaluate_observed_castable_hand(core::slice::from_ref(card), &player, &enemies)
    };
    assert!(matches!(
        decision(&observed, 5014.0),
        CombatDecision::Pass { .. }
    ));
    assert!(matches!(
        decision(&free, 5014.0),
        CombatDecision::PlayCard { .. }
    ));
    assert!(matches!(
        decision(&observed, 1006.0),
        CombatDecision::PlayCard { .. }
    ));

    let pool = CombatPips::new(7, 0, 0);
    assert!(!pool.can_afford(&observed, MagicSchool::Fire));
    assert!(pool.can_afford(&free, MagicSchool::Fire));
}

#[test]
fn test_power_pip_accounting_same_school_vs_off_school() {
    let pips = CombatPips::new(1, 2, 0); // 1 regular pip, 2 power pips

    // Same school (Fire card for Fire player): 1 + 2*2 = 5 effective pips
    assert_eq!(pips.effective_pips(MagicSchool::Fire, MagicSchool::Fire), 5);

    // Balance is off-school for Fire without mastery: 1 + 2 = 3.
    assert_eq!(
        pips.effective_pips(MagicSchool::Balance, MagicSchool::Fire),
        3
    );

    // Off-school (Storm card for Fire player without mastery): 1 + 2*1 = 3 effective pips
    assert_eq!(
        pips.effective_pips(MagicSchool::Storm, MagicSchool::Fire),
        3
    );

    let fire_spell_4pip = CombatCardCandidate::new(
        0,
        "Meteor Strike",
        MagicSchool::Fire,
        4,
        SpellCardType::DamageAoE,
    );
    let storm_spell_4pip = CombatCardCandidate::new(
        1,
        "Kraken",
        MagicSchool::Storm,
        4,
        SpellCardType::DamageSingle,
    );

    assert!(pips.can_afford(&fire_spell_4pip, MagicSchool::Fire));
    assert!(!pips.can_afford(&storm_spell_4pip, MagicSchool::Fire));
}

#[test]
fn test_lethal_kill_threshold_priority() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.25); // +25% gear damage
    let pips = CombatPips::new(0, 3, 0); // 6 effective pips

    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 450.0);
    let enemies = vec![
        CombatantState::new(0, "Lost Soul", MagicSchool::Death, 120.0), // Low health enemy
        CombatantState::new(1, "Skeletal Pirate", MagicSchool::Death, 350.0),
    ];

    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Fire Blade",
            MagicSchool::Fire,
            2,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35),
        CombatCardCandidate::new(
            1,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0), // 100 * 1.25 = 125 >= 120 lethal!
        CombatCardCandidate::new(
            2,
            "Sunbird",
            MagicSchool::Fire,
            3,
            SpellCardType::DamageSingle,
        )
        .with_damage(300.0),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::PlayCard {
            slot_index,
            target_index,
            is_lethal,
            spell_name,
            ..
        } => {
            assert!(is_lethal, "Evaluator must recognize lethal kill threshold");
            assert_eq!(slot_index, 1, "Must pick Firecat to lethal Lost Soul");
            assert_eq!(target_index, 0, "Must target Lost Soul on pedestal 0");
            assert_eq!(spell_name, "Firecat");
        }
        _ => panic!("Expected PlayCard with lethal kill"),
    }
}

#[test]
fn test_aoe_priority_in_multi_enemy_encounter() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.20);
    let pips = CombatPips::new(0, 2, 0); // 4 effective pips

    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 400.0);
    let enemies = vec![
        CombatantState::new(0, "Field Guard A", MagicSchool::Death, 300.0),
        CombatantState::new(1, "Field Guard B", MagicSchool::Death, 320.0),
    ];

    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Sunbird",
            MagicSchool::Fire,
            3,
            SpellCardType::DamageSingle,
        )
        .with_damage(310.0),
        CombatCardCandidate::new(
            1,
            "Meteor Strike",
            MagicSchool::Fire,
            4,
            SpellCardType::DamageAoE,
        )
        .with_damage(320.0),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::PlayCard {
            slot_index,
            target_index,
            spell_name,
            ..
        } => {
            assert_eq!(slot_index, 1);
            assert_eq!(target_index, 0, "AoE spells must target pedestal 0");
            assert_eq!(spell_name, "Meteor Strike");
        }
        _ => panic!("Expected Meteor Strike AoE play"),
    }
}

#[test]
fn test_buff_stacking_when_no_lethal_kill() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.10);
    let pips = CombatPips::new(2, 1, 0); // 4 effective pips

    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 500.0);
    let enemies = vec![
        CombatantState::new(0, "Baron Rotunda", MagicSchool::Death, 1200.0), // Boss cannot be one-shot
    ];

    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Fire Blade",
            MagicSchool::Fire,
            2,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35),
        CombatCardCandidate::new(
            1,
            "Sunbird",
            MagicSchool::Fire,
            3,
            SpellCardType::DamageSingle,
        )
        .with_damage(320.0),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::PlayCard {
            slot_index,
            target_index,
            spell_name,
            is_lethal,
            ..
        } => {
            assert!(!is_lethal);
            assert_eq!(
                slot_index, 0,
                "Must prioritize blade stacking when lethal kill is impossible"
            );
            assert_eq!(
                target_index, 4,
                "Self blade must target player on pedestal 4"
            );
            assert_eq!(spell_name, "Fire Blade");
        }
        _ => panic!("Expected Fire Blade play"),
    }
}

#[test]
fn test_critical_health_healing_priority() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.10);
    let pips = CombatPips::new(2, 0, 0); // 2 pips

    // Player health 100 / 500 = 20% (< 30% critical threshold)
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 100.0).with_max_health(500.0);
    let enemies = vec![CombatantState::new(0, "Boss", MagicSchool::Death, 800.0)];

    let hand = vec![
        CombatCardCandidate::new(0, "Pixie", MagicSchool::Life, 2, SpellCardType::HealSelf)
            .with_heal(420.0),
        CombatCardCandidate::new(
            1,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::PlayCard {
            slot_index,
            target_index,
            spell_name,
            ..
        } => {
            assert_eq!(
                slot_index, 0,
                "Must prioritize healing when below critical health threshold"
            );
            assert_eq!(
                target_index, 4,
                "Self heal must target player on pedestal 4"
            );
            assert_eq!(spell_name, "Pixie");
        }
        _ => panic!("Expected Pixie heal play"),
    }
}

#[test]
fn test_pass_when_no_affordable_cards() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.10);
    let pips = CombatPips::new(0, 0, 0); // 0 pips

    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 500.0);
    let enemies = vec![CombatantState::new(0, "Enemy", MagicSchool::Death, 200.0)];

    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Fire Blade",
            MagicSchool::Fire,
            2,
            SpellCardType::BladeSelf,
        ),
        CombatCardCandidate::new(
            1,
            "Sunbird",
            MagicSchool::Fire,
            3,
            SpellCardType::DamageSingle,
        ),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::Pass { reason } => {
            assert!(reason.contains("No affordable cards"));
        }
        _ => panic!("Expected Pass when pips are insufficient"),
    }
}

#[test]
fn test_boss_cheat_forbid_traps_constraint() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.20);
    let pips = CombatPips::new(0, 2, 0); // 4 effective pips

    // Player already has 2 blades active (so blade stacking won't trigger)
    let player =
        CombatantState::new(4, "Player", MagicSchool::Fire, 500.0).with_blades(vec![0.35, 0.40]);

    // Shane von Shane with cheat: Vampire interrupt on trap placement -> CounterConstraint::ForbidTraps
    let shane_cheat = BossCheatRule::new(
        "Shane Vampire Trap Interrupt",
        CheatTriggerCondition::SpellCastType(SpellCardType::TrapEnemy),
        CheatInterruptPhase::ImmediateReaction,
        CheatEffect::CastSpell {
            spell_name: "Monster Vampire".into(),
            target_pedestal: 4,
        },
    )
    .with_counter_constraint(CounterConstraint::ForbidTraps);

    let enemies = vec![
        CombatantState::new(0, "Shane von Shane", MagicSchool::Death, 5000.0)
            .with_cheat(shane_cheat),
    ];

    let hand = vec![
        CombatCardCandidate::new(0, "Feint", MagicSchool::Death, 1, SpellCardType::TrapEnemy)
            .with_buff(0.70),
        CombatCardCandidate::new(
            1,
            "Sunbird",
            MagicSchool::Fire,
            3,
            SpellCardType::DamageSingle,
        )
        .with_damage(300.0),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::PlayCard {
            slot_index,
            spell_name,
            is_lethal,
            ..
        } => {
            assert!(!is_lethal);
            assert_eq!(
                slot_index, 1,
                "Must skip Feint due to ForbidTraps cheat and select Sunbird fallback"
            );
            assert_eq!(spell_name, "Sunbird");
        }
        _ => panic!("Expected Sunbird fallback play"),
    }
}

#[test]
fn test_boss_cheat_forbid_blades_constraint() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.20);
    let pips = CombatPips::new(0, 2, 0); // 4 pips

    // Player has 0 blades, so normally blade stacking would trigger
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 600.0);

    // Belloq cheat: cheats when bladed -> CounterConstraint::ForbidBlades
    let belloq_cheat = BossCheatRule::new(
        "Belloq Blade Retaliation",
        CheatTriggerCondition::SpellCastType(SpellCardType::BladeSelf),
        CheatInterruptPhase::ImmediateReaction,
        CheatEffect::CastSpell {
            spell_name: "Ra".into(),
            target_pedestal: 0,
        },
    )
    .with_counter_constraint(CounterConstraint::ForbidBlades);

    let enemies = vec![
        CombatantState::new(0, "Belloq", MagicSchool::Balance, 4000.0).with_cheat(belloq_cheat),
    ];

    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Fire Blade",
            MagicSchool::Fire,
            2,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35),
        CombatCardCandidate::new(
            1,
            "Sunbird",
            MagicSchool::Fire,
            3,
            SpellCardType::DamageSingle,
        )
        .with_damage(310.0),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::PlayCard {
            slot_index,
            spell_name,
            ..
        } => {
            assert_eq!(
                slot_index, 1,
                "Must skip Fire Blade due to ForbidBlades cheat and select Sunbird"
            );
            assert_eq!(spell_name, "Sunbird");
        }
        _ => panic!("Expected Sunbird attack"),
    }
}

#[test]
fn test_boss_cheat_damage_cap_and_dot_priority() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.50); // +50% gear dmg
    let pips = CombatPips::new(0, 4, 0); // 8 effective pips

    let player =
        CombatantState::new(4, "Player", MagicSchool::Fire, 800.0).with_blades(vec![0.40, 0.45]); // Massive blades active

    // Boss has a 1,000 damage cap per hit cheat and requires damage-over-time spells
    let damage_cap_cheat = BossCheatRule::new(
        "Cronus Immortal Damage Barrier",
        CheatTriggerCondition::RoundNumber {
            modulo: 1,
            offset: 0,
        },
        CheatInterruptPhase::PassiveAura,
        CheatEffect::ApplyAura {
            aura_name: "DamageCapAura".into(),
        },
    )
    .with_counter_constraint(CounterConstraint::CapDamagePerHit(1000.0));

    let dot_req_cheat = BossCheatRule::new(
        "Tartarus Shield Requires DoT",
        CheatTriggerCondition::SpellCastType(SpellCardType::DamageSingle),
        CheatInterruptPhase::ImmediateReaction,
        CheatEffect::RemoveWards,
    )
    .with_counter_constraint(CounterConstraint::RequireDamageOverTime);

    let enemies = vec![
        CombatantState::new(0, "Tartarus Boss", MagicSchool::Death, 2500.0)
            .with_cheat(damage_cap_cheat)
            .with_cheat(dot_req_cheat),
    ];

    // Card 0: Huge single hit spell (Efreet: 895 base damage * 1.5 gear * 1.4 blade * 1.45 blade = 2,725 damage)
    // Normally 2,725 would be lethal against 2,500 health!
    // But with CapDamagePerHit(1000.0), damage is capped at 1,000, so NOT lethal.
    // Card 1: DoT spell (Fire Dragon: 440 base initial + burn)
    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Efreet",
            MagicSchool::Fire,
            8,
            SpellCardType::DamageSingle,
        )
        .with_damage(895.0),
        CombatCardCandidate::new(
            1,
            "Fire Dragon",
            MagicSchool::Fire,
            7,
            SpellCardType::DamageOverTime,
        )
        .with_damage(440.0),
    ];

    // First: verify estimate_damage honors the cap
    let raw_efreet_est = evaluator.estimate_damage(&hand[0], &player.blades, &enemies[0]);
    assert_eq!(
        raw_efreet_est, 1000.0,
        "Damage cap must clamp single hit damage estimate to 1000.0"
    );

    // Second: evaluate turn - must prioritize DoT card due to RequireDamageOverTime constraint
    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::PlayCard {
            slot_index,
            spell_name,
            target_index,
            ..
        } => {
            assert_eq!(
                slot_index, 1,
                "Must prioritize Fire Dragon DoT spell over direct hit due to RequireDamageOverTime"
            );
            assert_eq!(spell_name, "Fire Dragon");
            assert_eq!(target_index, 0);
        }
        _ => panic!("Expected Fire Dragon DoT play"),
    }
}

#[test]
fn test_boss_cheat_forbid_healing_constraint() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.10);
    let pips = CombatPips::new(2, 0, 0); // 2 pips

    // Player health 100 / 500 = 20% (< 30% critical threshold)
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 100.0).with_max_health(500.0);

    // Malistaire: Heals trigger instant lethal retribution -> CounterConstraint::ForbidHealing
    let malistaire_cheat = BossCheatRule::new(
        "Malistaire Doom And Gloom Retaliation",
        CheatTriggerCondition::SpellCastType(SpellCardType::HealSelf),
        CheatInterruptPhase::ImmediateReaction,
        CheatEffect::CastSpell {
            spell_name: "Shadow Gaze".into(),
            target_pedestal: 4,
        },
    )
    .with_counter_constraint(CounterConstraint::ForbidHealing);

    let enemies =
        vec![
            CombatantState::new(0, "Malistaire the Undying", MagicSchool::Death, 8000.0)
                .with_cheat(malistaire_cheat),
        ];

    let hand = vec![
        CombatCardCandidate::new(2, "Link", MagicSchool::Fire, 1, SpellCardType::DamageSingle)
            .with_damage(1.0)
            .with_heal(400.0),
        CombatCardCandidate::new(0, "Pixie", MagicSchool::Life, 2, SpellCardType::HealSelf)
            .with_heal(420.0),
        CombatCardCandidate::new(
            1,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);

    match decision {
        CombatDecision::PlayCard {
            slot_index,
            spell_name,
            ..
        } => {
            assert_eq!(
                slot_index, 1,
                "Must skip Pixie heal due to ForbidHealing cheat and select Firecat"
            );
            assert_eq!(spell_name, "Firecat");
        }
        _ => panic!("Expected Firecat fallback attack"),
    }
}

#[test]
fn test_evaluator_selects_highest_magnitude_buff_and_dot() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.20);
    let pips = CombatPips::new(0, 4, 0); // 8 pips

    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 500.0);
    let enemies = vec![CombatantState::new(
        0,
        "High Health Boss",
        MagicSchool::Death,
        10000.0,
    )];

    // 1. Blade selection: slot 0 has Fireblade (+35%), slot 1 has Sharpened Blade (+45%)
    let hand_blades = vec![
        CombatCardCandidate::new(
            0,
            "Fire Blade",
            MagicSchool::Fire,
            2,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35),
        CombatCardCandidate::new(
            1,
            "Sharpened Fire Blade",
            MagicSchool::Fire,
            2,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.45),
    ];

    let decision_blade = evaluator.evaluate_turn(&pips, &hand_blades, &player, &enemies);
    match decision_blade {
        CombatDecision::PlayCard {
            slot_index,
            spell_name,
            ..
        } => {
            assert_eq!(
                slot_index, 1,
                "Evaluator must pick the highest buff percentage blade (+45% over +35%)"
            );
            assert_eq!(spell_name, "Sharpened Fire Blade");
        }
        _ => panic!("Expected PlayCard blade play"),
    }

    // 2. DoT selection: boss requires DoT; slot 0 has Fire Elf (150 base), slot 1 has Fire Dragon (440 base)
    let dot_cheat = BossCheatRule::new(
        "Require DoT Shield",
        CheatTriggerCondition::RoundNumber {
            modulo: 1,
            offset: 0,
        },
        CheatInterruptPhase::PassiveAura,
        CheatEffect::ApplyAura {
            aura_name: "ShieldAura".into(),
        },
    )
    .with_counter_constraint(CounterConstraint::RequireDamageOverTime);

    let enemies_dot = vec![
        CombatantState::new(0, "Shielded Boss", MagicSchool::Death, 10000.0).with_cheat(dot_cheat),
    ];

    let hand_dots = vec![
        CombatCardCandidate::new(
            0,
            "Fire Elf",
            MagicSchool::Fire,
            2,
            SpellCardType::DamageOverTime,
        )
        .with_damage(150.0),
        CombatCardCandidate::new(
            1,
            "Fire Dragon",
            MagicSchool::Fire,
            7,
            SpellCardType::DamageOverTime,
        )
        .with_damage(440.0),
    ];

    let decision_dot = evaluator.evaluate_turn(&pips, &hand_dots, &player, &enemies_dot);
    match decision_dot {
        CombatDecision::PlayCard {
            slot_index,
            spell_name,
            ..
        } => {
            assert_eq!(
                slot_index, 1,
                "Evaluator must pick the highest base damage DoT card (Fire Dragon over Fire Elf)"
            );
            assert_eq!(spell_name, "Fire Dragon");
        }
        _ => panic!("Expected PlayCard DoT play"),
    }
}

#[test]
fn test_evaluator_selects_highest_buff_trap_in_either_hand_order() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.20);
    let pips = CombatPips::new(0, 4, 0);
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 500.0);
    let enemies = vec![CombatantState::new(
        0,
        "High Health Boss",
        MagicSchool::Death,
        10000.0,
    )];

    let weak = |slot: usize| {
        CombatCardCandidate::new(
            slot,
            "Weak Trap",
            MagicSchool::Fire,
            2,
            SpellCardType::TrapEnemy,
        )
        .with_buff(0.25)
    };
    let strong = |slot: usize| {
        CombatCardCandidate::new(
            slot,
            "Strong Trap",
            MagicSchool::Fire,
            2,
            SpellCardType::TrapEnemy,
        )
        .with_buff(0.50)
    };

    for (hand, expected_slot) in [(vec![weak(0), strong(1)], 1), (vec![strong(0), weak(1)], 0)] {
        match evaluator.evaluate_turn(&pips, &hand, &player, &enemies) {
            CombatDecision::PlayCard {
                slot_index,
                spell_name,
                target_index,
                ..
            } => {
                assert_eq!(slot_index, expected_slot);
                assert_eq!(spell_name, "Strong Trap");
                assert_eq!(target_index, 0);
            }
            _ => panic!("Expected PlayCard trap play"),
        }
    }
}

// --- Ward and critical-hit modeling, informed by the installed client's resolver
// pipeline naming distinct ProcessWards/ProcessCriticalHitEffect steps (see the
// module-level doc comment on combat_turn_evaluator.rs). No formula was recovered from
// that decompile, only that the mechanics exist and are distinct from resistance/blades.

#[test]
fn test_ward_absorbs_damage_distinctly_from_resistance() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let card = CombatCardCandidate::new(
        0,
        "Fire Cat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(100.0);

    let unwarded = CombatantState::new(0, "Target", MagicSchool::Death, 1000.0);
    let warded = CombatantState::new(0, "Target", MagicSchool::Death, 1000.0).with_wards(vec![0.5]);

    assert_eq!(evaluator.estimate_damage(&card, &[], &unwarded), 100.0);
    // A single -50% ward halves the hit.
    assert_eq!(evaluator.estimate_damage(&card, &[], &warded), 50.0);

    // Stacked wards compound (multiply the surviving fraction), matching how traps/blades
    // already stack in this estimator, rather than summing their percentages to 100%+.
    let double_warded =
        CombatantState::new(0, "Target", MagicSchool::Death, 1000.0).with_wards(vec![0.5, 0.5]);
    assert_eq!(evaluator.estimate_damage(&card, &[], &double_warded), 25.0);

    // A ward and school resistance both apply; neither substitutes for the other.
    let warded_and_resistant = CombatantState::new(0, "Target", MagicSchool::Death, 1000.0)
        .with_resistance(0.2)
        .with_wards(vec![0.5]);
    assert_eq!(
        evaluator.estimate_damage(&card, &[], &warded_and_resistant),
        40.0 // 100 * (1 - 0.2) * (1 - 0.5)
    );
}

#[test]
fn test_ward_still_withholds_lethal_when_unwarded_hit_would_have_killed() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(1, 0, 0);
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 500.0);
    let hand = vec![CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(100.0)];

    // Without a ward, 100 damage is lethal to a 90-health enemy.
    let unwarded = vec![CombatantState::new(0, "Weak", MagicSchool::Death, 90.0)];
    match evaluator.evaluate_turn(&pips, &hand, &player, &unwarded) {
        CombatDecision::PlayCard { is_lethal, .. } => assert!(is_lethal),
        other => panic!("expected a lethal PlayCard, got {other:?}"),
    }

    // The same hit, warded, survives -- the evaluator must not still call it lethal.
    let warded =
        vec![CombatantState::new(0, "Warded", MagicSchool::Death, 90.0).with_wards(vec![0.5])];
    match evaluator.evaluate_turn(&pips, &hand, &player, &warded) {
        CombatDecision::PlayCard {
            is_lethal,
            estimated_damage,
            ..
        } => {
            assert_eq!(estimated_damage, 50.0);
            assert!(!is_lethal);
        }
        other => panic!("expected a non-lethal PlayCard, got {other:?}"),
    }
}

#[test]
fn test_critical_hit_is_an_expected_value_not_a_guaranteed_roll() {
    let base = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let crit = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_critical_hit(0.4, 0.5);
    let card = CombatCardCandidate::new(
        0,
        "Fire Cat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(100.0);
    let target = CombatantState::new(0, "Target", MagicSchool::Death, 1000.0);

    assert_eq!(base.estimate_damage(&card, &[], &target), 100.0);
    // Expected value: 100 * (1 + 0.4*0.5) = 120, never the full 150 a landed crit would do.
    assert_eq!(crit.estimate_damage(&card, &[], &target), 120.0);

    // Zero chance or zero bonus must be a no-op, same as before critical hits existed.
    assert_eq!(
        CombatTurnEvaluator::new(MagicSchool::Fire, 0.0)
            .with_critical_hit(0.0, 0.5)
            .estimate_damage(&card, &[], &target),
        100.0
    );
    assert_eq!(
        CombatTurnEvaluator::new(MagicSchool::Fire, 0.0)
            .with_critical_hit(0.4, 0.0)
            .estimate_damage(&card, &[], &target),
        100.0
    );
}

#[test]
fn test_critical_hit_expectation_does_not_make_a_close_hit_lethal() {
    let pips = CombatPips::new(1, 0, 0);
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 500.0);
    let hand = vec![CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(100.0)];
    // 100 damage does not kill 110 health without a crit chance factored in.
    let enemies = vec![CombatantState::new(0, "Tough", MagicSchool::Death, 110.0)];

    let without_crit = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    match without_crit.evaluate_turn(&pips, &hand, &player, &enemies) {
        CombatDecision::PlayCard { is_lethal, .. } => assert!(!is_lethal),
        other => panic!("expected a non-lethal PlayCard, got {other:?}"),
    }

    // The expected 125 can exceed 110 while the non-critical hit still leaves 10 health.
    let with_crit = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_critical_hit(0.5, 0.5);
    match with_crit.evaluate_turn(&pips, &hand, &player, &enemies) {
        CombatDecision::PlayCard {
            is_lethal,
            estimated_damage,
            ..
        } => {
            assert_eq!(estimated_damage, 125.0);
            assert!(!is_lethal);
        }
        other => panic!("expected a non-lethal PlayCard, got {other:?}"),
    }
}

#[test]
fn test_possible_critical_kill_does_not_take_finisher_priority_over_a_blade() {
    let pips = CombatPips::new(1, 0, 0);
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 500.0);
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_critical_hit(0.5, 0.5);
    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0),
        CombatCardCandidate::new(
            1,
            "Fire Blade",
            MagicSchool::Fire,
            0,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.3),
    ];
    for (health, expected_slot, lethal) in [(110.0, 1, false), (100.0, 0, true)] {
        let enemies = [CombatantState::new(0, "Target", MagicSchool::Death, health)];
        let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);
        assert!(
            matches!(decision, CombatDecision::PlayCard { slot_index, is_lethal, .. }
                if slot_index == expected_slot && is_lethal == lethal),
            "unexpected decision for {health} HP: {decision:?}"
        );
    }
}

#[test]
fn test_existing_twelve_tests_unaffected_by_default_ward_and_crit_fields() {
    // Guards the backward-compatible defaults: a freshly-built CombatantState has no
    // wards, and CombatTurnEvaluator::new leaves critical hit at zero, so every call
    // site written before this change keeps behaving exactly as it did before.
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.25);
    assert_eq!(evaluator.critical_chance, 0.0);
    assert_eq!(evaluator.critical_damage_bonus, 0.0);
    let target = CombatantState::new(0, "Target", MagicSchool::Death, 100.0);
    assert!(target.wards.is_empty());
    assert_eq!(target.critical_block_chance, 0.0);
}

#[test]
fn test_stat_rebalance_piecewise_curve() {
    // 1. Weakness / boost: negative resistance is unmitigated
    assert_eq!(stat_rebalance_resistance(-0.30, 0.50), -0.30);

    // 2. Below threshold (0.50): exactly linear
    assert_eq!(stat_rebalance_resistance(0.20, 0.50), 0.20);
    assert_eq!(stat_rebalance_resistance(0.50, 0.50), 0.50);

    // 3. Above threshold (0.50): diminishing returns
    let res_70 = stat_rebalance_resistance(0.70, 0.50);
    assert!(
        res_70 > 0.50 && res_70 < 0.70,
        "70% raw resist must be diminished below 0.70"
    );

    let res_100 = stat_rebalance_resistance(1.00, 0.50);
    assert!(
        res_100 > res_70 && res_100 < 1.0,
        "100% raw resist must never reach complete immunity (1.0)"
    );
}

#[test]
fn test_target_critical_block_mitigation() {
    let card = CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(100.0);

    // 50% crit chance, 50% bonus
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_critical_hit(0.5, 0.5);

    // Target with 0% block: expected = 100 * (1 + 0.5 * 0.5) = 125
    let target_noblock = CombatantState::new(0, "Target", MagicSchool::Death, 200.0);
    assert_eq!(
        evaluator.estimate_damage(&card, &[], &target_noblock),
        125.0
    );

    // Target with 50% block: effective_crit_chance = 0.5 * (1 - 0.5) = 0.25 -> expected = 100 * (1 + 0.25 * 0.5) = 112.5
    let target_halfblock =
        CombatantState::new(0, "Target", MagicSchool::Death, 200.0).with_critical_block(0.5);
    assert_eq!(
        evaluator.estimate_damage(&card, &[], &target_halfblock),
        112.5
    );

    // Target with 100% block: effective_crit_chance = 0 -> expected = 100.0 (all crits blocked)
    let target_fullblock =
        CombatantState::new(0, "Target", MagicSchool::Death, 200.0).with_critical_block(1.0);
    assert_eq!(
        evaluator.estimate_damage(&card, &[], &target_fullblock),
        100.0
    );
}

#[test]
fn test_archmastery_school_pips_and_spellement_costs() {
    // Player is Fire, has 1 regular pip, 1 power pip, and 1 Life school pip (Archmastery)
    let pips = CombatPips::new(1, 1, 0).with_school_pip(MagicSchool::Life, 1);

    assert_eq!(pips.effective_pips(MagicSchool::Fire, MagicSchool::Fire), 5);

    // 1. Off-school Life spell: 1 regular pip (1) + 1 power pip (1) + 1 Life school pip (2) = 4 effective Life pips
    assert_eq!(pips.effective_pips(MagicSchool::Life, MagicSchool::Fire), 4);

    // 2. Off-school Storm spell (no Storm school pip): 1 reg (1) + 1 pwr (1) + 1 Life pip (1) = 3 effective Storm pips
    assert_eq!(
        pips.effective_pips(MagicSchool::Storm, MagicSchool::Fire),
        3
    );

    // 3. A dedicated Life pip leaves only two units for the regular cost.
    let lore_card = CombatCardCandidate::new(
        0,
        "Ratatoskr's Spin",
        MagicSchool::Life,
        4,
        SpellCardType::DamageAoE,
    )
    .with_school_pip_cost(1);
    assert!(!pips.can_afford(&lore_card, MagicSchool::Fire));
    let mut matching_regular_cost = lore_card;
    matching_regular_cost.pip_cost = 2;
    assert!(pips.can_afford(&matching_regular_cost, MagicSchool::Fire));

    // 4. Spellement card requiring 2 Life school pips (only have 1) -> cannot afford
    let high_lore_card = CombatCardCandidate::new(
        1,
        "High Tier Lore",
        MagicSchool::Life,
        4,
        SpellCardType::DamageAoE,
    )
    .with_school_pip_cost(2);
    assert!(!pips.can_afford(&high_lore_card, MagicSchool::Fire));
}

#[test]
fn test_evaluator_skips_a_lethal_card_that_double_counts_its_dedicated_pip() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(1, 0, 1).with_school_pip(MagicSchool::Fire, 1);
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 450.0);
    let enemy = CombatantState::new(0, "Target", MagicSchool::Life, 100.0);
    let high_damage = CombatCardCandidate::new(
        0,
        "Dual cost",
        MagicSchool::Fire,
        3,
        SpellCardType::DamageSingle,
    )
    .with_school_pip_cost(1)
    .with_damage(200.0);
    let affordable = CombatCardCandidate::new(
        1,
        "Regular cost",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(120.0);
    assert!(matches!(
        evaluator.evaluate_turn(&pips, &[high_damage, affordable], &player, &[enemy]),
        CombatDecision::PlayCard { slot_index: 1, .. }
    ));
    assert_eq!(pips.get_school_pips(MagicSchool::Fire), 1);
}

#[test]
fn test_continuous_shadow_pip_gauge_telemetry() {
    // Grounded in CombatParticipant::CheckShadowPip (combat-quest-decompiled.c L2419)
    // accumulated_progress = 0.8, threshold = 1.0, count = 1
    let mut gauge = ShadowPipGauge::new(0.8, 1.0, 1);
    gauge.base_generation_rate = 0.05;
    gauge.rating_modifier = 0.10;

    assert_eq!(gauge.progress_ratio(), 0.8);
    // effective_rate = 0.15; progress 0.8 + 0.15 = 0.95 < 1.0 -> false
    assert!(!gauge.will_generate_next_round());

    // Advance progress
    gauge.accumulated_progress = 0.90;
    // progress 0.90 + 0.15 = 1.05 >= 1.0 -> will generate next round
    assert!(gauge.will_generate_next_round());

    let pips = CombatPips::new(2, 2, 0).with_shadow_gauge(gauge);
    assert_eq!(pips.shadow_pips, 1);
    assert!(pips.shadow_gauge.is_some());
    assert_eq!(pips.shadow_gauge.unwrap().discrete_shadow_pips, 1);
}

#[test]
fn test_shadow_magic_backlash_accumulation_and_damage() {
    // Grounded in CombatParticipant::AddBacklash (0x142093820)
    // 3 turn transformation duration, 30% initial backlash
    let mut transformation = ShadowTransformationState::new(3, 30);
    assert!(transformation.is_transformed);
    assert_eq!(transformation.backlash_percent, 30);
    assert_eq!(transformation.turns_remaining, 3);

    // Casting favored spell reduces backlash by 20%
    transformation.adjust_backlash(-20);
    assert_eq!(transformation.backlash_percent, 10);

    // Casting unfavorable spell increases backlash by 35%
    transformation.adjust_backlash(35);
    assert_eq!(transformation.backlash_percent, 45);

    // Backlash is clamped to 100% max
    transformation.adjust_backlash(100);
    assert_eq!(transformation.backlash_percent, 100);
    transformation.adjust_backlash(-60);
    assert_eq!(transformation.backlash_percent, 40);

    // Turn 1 advances: 2 turns remaining, no explosion yet
    assert_eq!(transformation.advance_turn(), None);
    assert_eq!(transformation.turns_remaining, 2);

    // Turn 2 advances: 1 turn remaining
    assert_eq!(transformation.advance_turn(), None);
    assert_eq!(transformation.turns_remaining, 1);

    // 40% backlash against 1500 max health = 600 damage
    assert_eq!(transformation.calculate_backlash_damage(1500.0), 600.0);

    // Turn 3 advances: transformation expires and backlash explodes!
    let backlash_pct = transformation.advance_turn();
    assert_eq!(backlash_pct, Some(40));
    assert!(!transformation.is_transformed);
    assert_eq!(
        ShadowTransformationState::damage_for_backlash(backlash_pct.unwrap(), 1500.0),
        600.0
    );
}

#[test]
fn test_pip_conversion_at_capacity() {
    // Grounded in Duel::UpdateOnePip (0x1420c5c60)
    // At capacity: 2 regular + 5 power = 7 pips total
    let mut pips = CombatPips::new(2, 5, 0);

    // Roll 0.25 <= 0.40 conversion chance -> succeeds
    let converted = pips.try_pip_conversion(0.40, 0.25);
    assert!(converted);
    assert_eq!(pips.regular_pips, 1);
    assert_eq!(pips.power_pips, 6);

    // Roll 0.50 > 0.40 conversion chance -> fails
    let failed_roll = pips.try_pip_conversion(0.40, 0.50);
    assert!(!failed_roll);
    assert_eq!(pips.regular_pips, 1);
    assert_eq!(pips.power_pips, 6);

    // Not at capacity (e.g. 1 regular + 4 power = 5 pips) -> never converts
    let mut low_pips = CombatPips::new(1, 4, 0);
    assert!(!low_pips.try_pip_conversion(1.0, 0.0));
    assert_eq!(low_pips.regular_pips, 1);
    assert_eq!(low_pips.power_pips, 4);
}

#[test]
fn test_pet_will_cast_candidate_flag() {
    // Grounded in CombatPlanningPhaseWindow::SendCombatMove (0x1407ae6a0) dispatching MSG_PETWILLCAST
    let card = CombatCardCandidate::new(
        0,
        "Will Cast Frozen Kraken",
        MagicSchool::Ice,
        4,
        SpellCardType::DamageSingle,
    )
    .as_pet_will_cast();
    assert!(card.is_pet_will_cast);
}

#[test]
fn test_spellement_tier_path_and_serialization_metadata() {
    // Grounded in TieredSpellManager and CombatPlanningPhaseWindow::SendCombatMove (all-matched-decompiled.c L64258)
    // MSG_COMBATMOVE serializes SelectedTieredSpellID = param_7
    let standard_card = CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    );
    assert!(!standard_card.is_spellement());
    assert_eq!(standard_card.tiered_spell_id(), None);

    // Upgraded Firecat Tier 3 Path A (PvE damage progression)
    let spellement_card_path_a = CombatCardCandidate::new(
        1,
        "Firecat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_spellement_tier(3, SpellementPath::PathA, 100452);

    assert!(spellement_card_path_a.is_spellement());
    assert_eq!(spellement_card_path_a.tiered_spell_id(), Some(100452));
    let tier_info = spellement_card_path_a.spellement_tier.unwrap();
    assert_eq!(tier_info.tier, 3);
    assert_eq!(tier_info.path, SpellementPath::PathA);
    assert_eq!(tier_info.tiered_spell_id, 100452);

    // Upgraded Firecat Tier 5 Path B (PvP utility / gambit)
    let spellement_card_path_b = CombatCardCandidate::new(
        2,
        "Firecat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_spellement_tier(5, SpellementPath::PathB, 100455);

    assert!(spellement_card_path_b.is_spellement());
    assert_eq!(spellement_card_path_b.tiered_spell_id(), Some(100455));
    assert_eq!(
        spellement_card_path_b.spellement_tier.unwrap().path,
        SpellementPath::PathB
    );
}

// ---------------------------------------------------------------------------
// M1 parity scenarios (docs/W101_COMBAT_EVAL_COMPARE.md): shared with the C#
// engine comparison tests in ProjectMaelstrom.Tests/W101CombatEngineComparisonTests.cs.
// ---------------------------------------------------------------------------

fn s1_firecat_card() -> CombatCardCandidate {
    CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        4,
        SpellCardType::DamageSingle,
    )
    .with_damage(60.0)
}

fn s1_setup() -> (
    CombatPips,
    CombatantState,
    Vec<CombatantState>,
    Vec<CombatCardCandidate>,
) {
    let pips = CombatPips::new(5, 1, 0); // 6 effective pips
    let player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 100.0);
    let enemies = vec![CombatantState::new(0, "Hubert", MagicSchool::Life, 120.0)];
    let hand = vec![s1_firecat_card()];
    (pips, player, enemies, hand)
}

#[test]
fn test_parity_scenario_s1_firecat_is_castable_and_picked() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let (pips, player, enemies, hand) = s1_setup();
    match evaluator.evaluate_turn(&pips, &hand, &player, &enemies) {
        CombatDecision::PlayCard {
            slot_index,
            total_cards,
            spell_name,
            estimated_damage,
            ..
        } => {
            assert_eq!(slot_index, 0);
            assert_eq!(total_cards, 1);
            assert_eq!(spell_name, "Firecat");
            assert!(
                estimated_damage >= 60.0,
                "Firecat base damage should be present: {estimated_damage}"
            );
        }
        other => panic!("S1 expected PlayCard on Firecat, got: {other:?}"),
    }
}

#[test]
fn test_parity_scenario_s3_high_cost_card_rejected() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let (pips, player, enemies, _hand) = s1_setup();
    let expensive = CombatCardCandidate::new(
        0,
        "Disintegrate",
        MagicSchool::Fire,
        10,
        SpellCardType::DamageSingle,
    )
    .with_damage(400.0);
    match evaluator.evaluate_turn(&pips, &[expensive], &player, &enemies) {
        CombatDecision::Pass { .. } => {}
        other => panic!("S3 expected Pass (card unaffordable), got: {other:?}"),
    }
}

#[test]
fn test_parity_scenario_s2_blades_boost_estimated_damage() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let (pips, _player, enemies, hand) = s1_setup();
    let without = match evaluator.evaluate_turn(&pips, &hand, &players_no_blades(), &enemies) {
        CombatDecision::PlayCard {
            estimated_damage, ..
        } => estimated_damage,
        other => panic!("S2 expected a card play without blades, got: {other:?}"),
    };
    let with = match evaluator.evaluate_turn(&pips, &hand, &players_with_blades(), &enemies) {
        CombatDecision::PlayCard {
            estimated_damage, ..
        } => estimated_damage,
        other => panic!("S2 expected a card play with blades, got: {other:?}"),
    };
    assert!(
        with > without,
        "player blades should multiply spell damage: {without} -> {with}"
    );
}

fn players_no_blades() -> CombatantState {
    CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 100.0)
}

fn players_with_blades() -> CombatantState {
    CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 100.0).with_blades(vec![2.0])
}

// M3 engine-settle dump: prints the three shared scenarios so the Rust and C# numbers can
// be compared side by side (docs/W101_COMBAT_EVAL_COMPARE.md). Prints only; no assertions.
#[test]
fn m3_dump_scenarios_for_comparison() {
    let (pips, _player, enemies, hand) = s1_setup();
    let no_blade = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let s1 = match no_blade.evaluate_turn(&pips, &hand, &players_no_blades(), &enemies) {
        CombatDecision::PlayCard {
            spell_name,
            estimated_damage,
            is_lethal,
            ..
        } => format!("PlayCard {spell_name} dmg={estimated_damage:.1} lethal={is_lethal}"),
        other => format!("{other:?}"),
    };
    let s2 = match no_blade.evaluate_turn(&pips, &hand, &players_with_blades(), &enemies) {
        CombatDecision::PlayCard {
            spell_name,
            estimated_damage,
            is_lethal,
            ..
        } => format!("PlayCard {spell_name} dmg={estimated_damage:.1} lethal={is_lethal}"),
        other => format!("{other:?}"),
    };
    let expensive = CombatCardCandidate::new(
        0,
        "Disintegrate",
        MagicSchool::Fire,
        10,
        SpellCardType::DamageSingle,
    )
    .with_damage(400.0);
    let s3 = match no_blade.evaluate_turn(&pips, &[expensive], &players_no_blades(), &enemies) {
        CombatDecision::Pass { reason } => format!("Pass reason={reason}"),
        other => format!("{other:?}"),
    };
    println!("M3-RUST S1={s1}");
    println!("M3-RUST S2={s2}");
    println!("M3-RUST S3={s3}");
}

// M3 unit contract: Rust blades are FRACTIONAL (0.35 == +35%). The C# engine stores the
// same blade as Percent (35.0). Values crossing the boundary must be converted, never
// copied — a raw 35.0 here would be +3500%. See docs/W101_COMBAT_EVAL_COMPARE.md (M3).
#[test]
fn m3_pinning_blade_unit_is_fractional() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let card = CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        4,
        SpellCardType::DamageSingle,
    )
    .with_damage(60.0);
    let enemies = vec![CombatantState::new(0, "Hubert", MagicSchool::Life, 10000.0)];
    let base = evaluator.estimate_damage(&card, &[], &enemies[0]);
    let one_blade = evaluator.estimate_damage(&card, &[0.35], &enemies[0]);
    assert!((base - 60.0).abs() < 1e-6, "no-blade baseline: {base}");
    assert!(
        (one_blade - 81.0).abs() < 1e-6,
        "0.35 blade must be +35%: {one_blade}"
    );
}

// M3 follow-up: gear/trap/resist/critical models dumped for cross-engine comparison
// (docs/W101_COMBAT_EVAL_COMPARE.md). All values are expected-value estimates, not rolls.
#[test]
fn m3_dump_defense_scenarios_for_comparison() {
    let card = CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        4,
        SpellCardType::DamageSingle,
    )
    .with_damage(100.0);
    let plain = CombatantState::new(0, "Hubert", MagicSchool::Life, 100000.0);
    let base = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let gear = CombatTurnEvaluator::new(MagicSchool::Fire, 0.25);
    let crit = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_critical_hit(0.5, 0.5);
    let trapped = plain.clone().with_traps(vec![0.25]);
    let resisted = plain.clone().with_resistance(0.2);
    let gear_base = base.estimate_damage(&card, &[], &plain);
    let gear_025 = gear.estimate_damage(&card, &[], &plain);
    let trap_025 = base.estimate_damage(&card, &[], &trapped);
    let resist_020 = base.estimate_damage(&card, &[], &resisted);
    let crit_50x50 = crit.estimate_damage(&card, &[], &plain);
    println!("M3-RUST gear_base={gear_base:.1}");
    println!("M3-RUST gear_025={gear_025:.1}");
    println!("M3-RUST trap_025={trap_025:.1}");
    println!("M3-RUST resist_020={resist_020:.1}");
    println!("M3-RUST crit_50x50={crit_50x50:.1}");
    for (name, value, expected) in [
        ("gear_base", gear_base, 100.0),
        ("gear_025", gear_025, 125.0),
        ("trap_025", trap_025, 125.0),
        ("resist_020", resist_020, 80.0),
        ("crit_50x50", crit_50x50, 125.0),
    ] {
        assert!(
            (value - expected).abs() < 1e-6,
            "{name}: {value} != {expected}"
        );
    }
}

// M3 DoT comparison: a boss requiring DoT must select the DoT card. Rust models the whole
// DoT as base damage; C# separates initial hit from DoT sum. See docs/W101_COMBAT_EVAL_COMPARE.md.
#[test]
fn m3_dump_dot_scenario_for_comparison() {
    let cheat = BossCheatRule::new(
        "DoT only",
        CheatTriggerCondition::SpellCastType(SpellCardType::DamageSingle),
        CheatInterruptPhase::ImmediateReaction,
        CheatEffect::RemoveWards,
    )
    .with_counter_constraint(CounterConstraint::RequireDamageOverTime);
    let enemy = CombatantState::new(0, "Boss", MagicSchool::Death, 10000.0).with_cheat(cheat);
    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Big Hit",
            MagicSchool::Fire,
            8,
            SpellCardType::DamageSingle,
        )
        .with_damage(500.0),
        CombatCardCandidate::new(
            1,
            "Fire Dragon",
            MagicSchool::Fire,
            7,
            SpellCardType::DamageOverTime,
        )
        .with_damage(100.0),
    ];
    let decision = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).evaluate_turn(
        &CombatPips::new(10, 0, 0),
        &hand,
        &CombatantState::new(4, "Hero", MagicSchool::Fire, 1000.0),
        &[enemy],
    );
    match decision {
        CombatDecision::PlayCard {
            spell_name,
            estimated_damage,
            ..
        } => {
            println!("M3-RUST dot_selected={spell_name} total={estimated_damage:.1}");
            assert_eq!(spell_name, "Fire Dragon");
            assert_eq!(estimated_damage, 100.0);
        }
        other => panic!("expected DoT card, got {other:?}"),
    }
}

#[test]
fn test_heavy_wards_defer_non_lethal_aoe_to_blade_setup() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(4, 0, 0);
    let player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 1000.0);
    let e1 = CombatantState::new(0, "Guard A", MagicSchool::Ice, 800.0).with_wards(vec![0.80]);
    let e2 = CombatantState::new(1, "Guard B", MagicSchool::Ice, 800.0).with_wards(vec![0.50]);
    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Meteor Strike",
            MagicSchool::Fire,
            4,
            SpellCardType::DamageAoE,
        )
        .with_damage(300.0),
        CombatCardCandidate::new(
            1,
            "Fireblade",
            MagicSchool::Fire,
            0,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &[e1, e2]);
    match decision {
        CombatDecision::PlayCard { spell_name, .. } => assert_eq!(spell_name, "Fireblade"),
        other => panic!("expected Fireblade setup over shielded non-lethal AoE, got {other:?}"),
    }
}

#[test]
fn test_zero_pip_wand_hit_breaks_heavy_ward_instead_of_wasting_expensive_hit() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(4, 0, 0);
    let player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 1000.0)
        .with_blades(vec![0.35, 0.45]); // already >= 2 blades
    let enemy =
        CombatantState::new(0, "Tower Boss", MagicSchool::Ice, 1200.0).with_wards(vec![0.80]);
    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Phoenix",
            MagicSchool::Fire,
            4,
            SpellCardType::DamageSingle,
        )
        .with_damage(500.0),
        CombatCardCandidate::new(
            1,
            "Wand Strike",
            MagicSchool::Fire,
            0,
            SpellCardType::DamageSingle,
        )
        .with_damage(80.0),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &[enemy]);
    match decision {
        CombatDecision::PlayCard { spell_name, .. } => assert_eq!(spell_name, "Wand Strike"),
        other => panic!("expected 0-pip wand hit to pop heavy ward, got {other:?}"),
    }
}

#[test]
fn test_evaluate_all_options_ranks_every_legal_card_target_and_pass() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(4, 0, 0);
    let mut player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 500.0);
    player.max_health = 1000.0;
    let e1 = CombatantState::new(0, "Mob A", MagicSchool::Ice, 120.0);
    let e2 = CombatantState::new(1, "Mob B", MagicSchool::Ice, 600.0);
    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(150.0),
        CombatCardCandidate::new(
            1,
            "Tower Shield",
            MagicSchool::Ice,
            0,
            SpellCardType::ShieldSelf,
        )
        .with_buff(0.50),
    ];

    let options = evaluator.evaluate_all_options(&pips, &hand, &player, &[e1, e2]);
    // Firecat vs e1, Firecat vs e2, Tower Shield on self, Pass = 4 explorable options
    assert_eq!(options.len(), 4);
    assert!(options[0].score > options[1].score);
    match &options[0].decision {
        CombatDecision::PlayCard {
            spell_name,
            target_index,
            is_lethal,
            ..
        } => {
            assert_eq!(spell_name, "Firecat");
            assert_eq!(*target_index, 0);
            assert!(*is_lethal);
        }
        other => panic!("expected lethal Firecat on Mob A first, got {other:?}"),
    }
}

#[test]
fn test_enchant_damage_pairing_turns_near_miss_into_lethal() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(2, 0, 0);
    let player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 1000.0);
    let enemy = CombatantState::new(0, "Skeleton", MagicSchool::Death, 350.0);
    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0),
        CombatCardCandidate::new(1, "Epic", MagicSchool::Sun, 0, SpellCardType::EnchantDamage)
            .with_damage(300.0),
    ];

    let options = evaluator.evaluate_all_options(&pips, &hand, &player, &[enemy]);
    let top = &options[0];
    assert_eq!(top.enchant_slot_index, Some(1));
    assert_eq!(top.enchant_name.as_deref(), Some("Epic"));
    match &top.decision {
        CombatDecision::PlayCard {
            slot_index,
            spell_name,
            estimated_damage,
            is_lethal,
            ..
        } => {
            assert_eq!(*slot_index, 0);
            assert_eq!(spell_name, "Firecat");
            assert!(*estimated_damage >= 350.0);
            assert!(*is_lethal);
        }
        other => panic!("expected enchanted Firecat lethal, got {other:?}"),
    }
}

#[test]
fn test_pierce_reduces_wards_then_school_resistance() {
    let base_eval = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pierce_eval = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_pierce(0.60);
    let card = CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(100.0);
    let target = CombatantState::new(0, "Shielded Boss", MagicSchool::Ice, 500.0)
        .with_wards(vec![0.50])
        .with_resistance(0.30);

    let without_pierce = base_eval.estimate_damage(&card, &[], &target);
    let with_pierce = pierce_eval.estimate_damage(&card, &[], &target);
    // Without pierce: 100 * 0.70 * 0.50 = 35.0
    // With 0.60 pierce: 0.50 consumes ward -> 0.10 left reduces 0.30 resist to 0.20 -> 100 * 0.80 = 80.0
    assert!((without_pierce - 35.0).abs() < 1e-6);
    assert!((with_pierce - 80.0).abs() < 1e-6);

    let card_pierce = card.with_pierce(0.20);
    // 0.60 gear + 0.20 card = 0.80 total pierce -> 0.50 ward + 0.30 resist = 0.0 -> 100.0
    assert!((pierce_eval.estimate_damage(&card_pierce, &[], &target) - 100.0).abs() < 1e-6);
}

#[test]
fn test_higher_accuracy_lethal_beats_lower_accuracy_lethal_at_same_cost() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Storm, 0.0);
    let pips = CombatPips::new(2, 0, 0);
    let player = CombatantState::new(4, "Diviner", MagicSchool::Storm, 1000.0);
    let enemy = CombatantState::new(0, "Mob", MagicSchool::Myth, 100.0);
    let hand = vec![
        CombatCardCandidate::new(
            0,
            "Storm Snake",
            MagicSchool::Storm,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(110.0)
        .with_accuracy(0.70),
        CombatCardCandidate::new(
            1,
            "Sun Serpent TC",
            MagicSchool::Storm,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(110.0)
        .with_accuracy(0.95),
    ];

    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &[enemy]);
    match decision {
        CombatDecision::PlayCard { spell_name, .. } => assert_eq!(spell_name, "Sun Serpent TC"),
        other => panic!("expected higher-accuracy lethal Sun Serpent TC, got {other:?}"),
    }
}

#[test]
fn test_hypergeometric_draw_prob_and_remaining_deck_context() {
    // 2 AoEs left in an 8-card draw pile, drawing 2 cards: 1 - (6/8)*(5/7) = 1 - 30/56 = 26/56
    let p = hypergeometric_draw_prob(8, 2, 2);
    assert!((p - (26.0 / 56.0)).abs() < 1e-6);
    assert_eq!(hypergeometric_draw_prob(5, 0, 2), 0.0);
    assert_eq!(hypergeometric_draw_prob(4, 3, 2), 1.0);

    // When remaining deck has high attack draw odds, BladeSelf scores higher than when deck has 0 attacks left.
    let pips = CombatPips::new(2, 0, 0);
    let player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 1000.0);
    let enemy = CombatantState::new(0, "Boss", MagicSchool::Ice, 1200.0);
    let hand = vec![CombatCardCandidate::new(
        0,
        "Fire Blade",
        MagicSchool::Fire,
        0,
        SpellCardType::BladeSelf,
    )
    .with_buff(0.35)];

    let with_hits = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_remaining_deck(vec![
        DeckRemainingEntry {
            card_type: SpellCardType::DamageAoE,
            copies: 3,
            base_damage: 320.0,
            pip_cost: 4,
        },
    ]);
    let without_hits = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_remaining_deck(vec![
        DeckRemainingEntry {
            card_type: SpellCardType::HealSelf,
            copies: 3,
            base_damage: 0.0,
            pip_cost: 2,
        },
    ]);

    let score_with =
        with_hits.evaluate_all_options(&pips, &hand, &player, &[enemy.clone()])[0].score;
    let score_without = without_hits.evaluate_all_options(&pips, &hand, &player, &[enemy])[0].score;
    assert!(score_with > score_without);
}

#[test]
fn test_non_stacking_blade_deduplication_and_sharpened_blade_pairing() {
    use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;

    let pack = CombatKnowledgePack::w101_default();
    let mut evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(2, 0, 0);

    // Player already has a trained Fireblade (+35%) active
    let mut player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 1000.0)
        .with_blades(vec![0.35])
        .with_active_blade_keys(vec!["Fireblade".to_string()]);
    let mut enemies = vec![CombatantState::new(0, "Boss", MagicSchool::Ice, 2000.0)];

    // Hand has another trained Fireblade (slot 0) and a Sun Sharpened Blade (slot 1)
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
            "Sharpened Blade",
            MagicSchool::Sun,
            0,
            SpellCardType::EnchantDamage,
        ),
    ];

    pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);

    // Plain Fireblade must be demoted below Pass (0.5 < 1.0), while Sharpened+Fireblade (+45%) wins!
    let options = evaluator.evaluate_all_options(&pips, &hand, &player, &enemies);
    assert_eq!(options[0].enchant_slot_index, Some(1));
    assert_eq!(options[0].enchant_name.as_deref(), Some("Sharpened Blade"));
    match &options[0].decision {
        CombatDecision::PlayCard { spell_name, .. } => assert_eq!(spell_name, "Fireblade"),
        other => panic!("expected Sharpened+Fireblade play, got {other:?}"),
    }

    // Without Sharpened Blade in hand, duplicate Fireblade yields to Pass rather than wasting a turn
    let solo_dup_options = evaluator.evaluate_all_options(&pips, &hand[..1], &player, &enemies);
    assert!(
        matches!(solo_dup_options[0].decision, CombatDecision::Pass { .. }),
        "duplicate non-stacking blade must yield to Pass, got {:?}",
        solo_dup_options[0]
    );
}

#[test]
fn test_softcoded_prism_placement_and_damage_school_conversion() {
    use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;

    let pack = CombatKnowledgePack::w101_default();
    let mut evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(4, 0, 0);
    let mut player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 1000.0);
    let mut enemies = vec![CombatantState::new(
        0,
        "Flame Guardian",
        MagicSchool::Fire,
        500.0,
    )];
    let mut hand = vec![
        CombatCardCandidate::new(
            0,
            "Sunbird",
            MagicSchool::Fire,
            3,
            SpellCardType::DamageSingle,
        )
        .with_damage(345.0),
        CombatCardCandidate::new(
            1,
            "Fire Prism",
            MagicSchool::Fire,
            0,
            SpellCardType::TrapEnemy,
        ),
    ];

    pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);

    // 1. Before Prism: Fire Guardian resists 80% Fire -> 345 * 0.20 = 69 dmg (non-lethal), so Fire Prism wins!
    assert!((evaluator.estimate_damage(&hand[0], &[], &enemies[0]) - 69.0).abs() < 1e-6);
    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);
    match decision {
        CombatDecision::PlayCard { spell_name, .. } => assert_eq!(spell_name, "Fire Prism"),
        other => panic!("expected Fire Prism before hitting same-school boss, got {other:?}"),
    }

    // 2. Once "Fire Prism" is observed in enemy.active_trap_keys, enrich_turn flips Fire->Ice (+35% boost!)
    enemies[0].active_trap_keys.push("Fire Prism".to_string());
    pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);

    // 345 * 1.35 = 465.75 dmg, AND second Fire Prism is suppressed so we don't double-flip!
    let boosted = evaluator.estimate_damage(&hand[0], &[], &enemies[0]);
    assert!((boosted - 465.75).abs() < 1e-6, "got {boosted}");
    let after_prism = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);
    match after_prism {
        CombatDecision::PlayCard { spell_name, .. } => assert_eq!(spell_name, "Sunbird"),
        other => panic!("expected Sunbird after prism is active, got {other:?}"),
    }
}

#[test]
fn threatened_wizard_defers_setup_at_forty_percent_without_assuming_the_enemy_cast() {
    let mut evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let setup =
        CombatCardCandidate::new(0, "Blade", MagicSchool::Fire, 0, SpellCardType::BladeSelf)
            .with_buff(0.45);
    let link =
        CombatCardCandidate::new(1, "Link", MagicSchool::Fire, 1, SpellCardType::DamageSingle)
            .with_damage(5.0)
            .with_heal(20.0);
    let hand = [setup, link];
    let foe = CombatantState::new(0, "Boss", MagicSchool::Ice, 1000.0);
    let threatened = foe.clone().with_enemy_pips(6);
    let player =
        |hp| CombatantState::new(4, "Wizard", MagicSchool::Fire, hp).with_max_health(1000.0);
    let name = |ranked: &[ScoredCombatOption]| match &ranked[0].decision {
        CombatDecision::PlayCard { spell_name, .. } => spell_name.clone(),
        other => panic!("unexpected {other:?}"),
    };
    let options = evaluator.evaluate_observed_options(&hand, &player(400.0), &[threatened.clone()]);
    assert_eq!(name(&options), "Link");
    assert!(options[0].rationale.contains("enemy pip pressure"));
    assert_eq!(
        name(&evaluator.evaluate_observed_options(&hand, &player(401.0), &[threatened.clone()])),
        "Blade"
    );
    assert_eq!(
        name(&evaluator.evaluate_observed_options(&hand, &player(400.0), &[foe])),
        "Blade"
    );
    let mut stunned = threatened.clone();
    stunned.is_stunned = true;
    assert_eq!(
        name(&evaluator.evaluate_observed_options(&hand, &player(400.0), &[stunned])),
        "Blade"
    );
    evaluator.max_damage_before_action = Some(300);
    let finisher = CombatCardCandidate::new(
        2,
        "Finish",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(1000.0);
    assert_eq!(
        name(&evaluator.evaluate_observed_options(
            &[hand[1].clone(), finisher],
            &player(400.0),
            &[threatened]
        )),
        "Finish"
    );
}

#[test]
fn up_to_sixty_percent_setup_preserves_the_best_direct_heal_when_pip_costs_are_known() {
    let eval = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let paid = CombatCardCandidate::new(
        0,
        "Paid blade",
        MagicSchool::Fire,
        1,
        SpellCardType::BladeSelf,
    )
    .with_buff(0.60);
    let free = CombatCardCandidate::new(
        1,
        "Free blade",
        MagicSchool::Fire,
        0,
        SpellCardType::BladeSelf,
    )
    .with_buff(0.20);
    let heal = CombatCardCandidate::new(2, "Satyr", MagicSchool::Life, 4, SpellCardType::HealSelf)
        .with_heal(860.0);
    let hand = [paid, free, heal];
    let enemies = [CombatantState::new(0, "Enemy", MagicSchool::Ice, 5000.0)];
    let player =
        |hp| CombatantState::new(4, "Wizard", MagicSchool::Fire, hp).with_max_health(1000.0);
    let scarce = CombatPips::new(4, 0, 0);
    let options = eval.evaluate_all_options(&scarce, &hand, &player(600.0), &enemies);
    assert!(matches!(
        &options[0].decision,
        CombatDecision::PlayCard { slot_index: 1, .. }
    ));
    let paid_option = options
        .iter()
        .find(|o| matches!(o.decision, CombatDecision::PlayCard { slot_index: 0, .. }))
        .unwrap();
    assert_eq!(
        paid_option.survival_priority,
        SurvivalPriority::DeferredSetup
    );
    assert!(paid_option.rationale.contains("unaffordable"));
    for options in [
        eval.evaluate_all_options(&scarce, &hand, &player(601.0), &enemies),
        eval.evaluate_all_options(&CombatPips::new(5, 0, 0), &hand, &player(600.0), &enemies),
        eval.evaluate_observed_options(&hand, &player(600.0), &enemies),
    ] {
        assert!(matches!(
            &options[0].decision,
            CombatDecision::PlayCard { slot_index: 0, .. }
        ));
    }
}

#[test]
fn reserve_conflicts_use_only_shared_resources_across_spell_schools() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let player = CombatantState::new(4, "Wizard", MagicSchool::Fire, 500.0).with_max_health(1000.0);
    let foes = [CombatantState::new(0, "Boss", MagicSchool::Ice, 5000.0)];
    let setup = CombatCardCandidate::new(
        0,
        "Blade",
        MagicSchool::Balance,
        2,
        SpellCardType::BladeSelf,
    )
    .with_buff(0.60);
    let heal = CombatCardCandidate::new(1, "Heal", MagicSchool::Life, 2, SpellCardType::HealSelf)
        .with_heal(100.0);
    let pool = CombatPips::new(0, 0, 1)
        .with_school_pip(MagicSchool::Balance, 1)
        .with_school_pip(MagicSchool::Life, 1);
    let deferred = |a, b| {
        evaluator
            .evaluate_all_options(&pool, &[a, b], &player, &foes)
            .iter()
            .any(|o| o.survival_priority == SurvivalPriority::DeferredSetup)
    };
    assert!(!deferred(setup.clone(), heal.clone()));
    let mut shadow_setup = setup.clone();
    let mut shadow_heal = heal.clone();
    shadow_setup.shadow_pip_cost = 1;
    shadow_heal.shadow_pip_cost = 1;
    assert!(deferred(shadow_setup, shadow_heal));
    let mut dedicated_setup = setup;
    dedicated_setup.school = MagicSchool::Life;
    dedicated_setup.pip_cost = 0;
    let mut dedicated_heal = heal;
    dedicated_heal.pip_cost = 0;
    assert!(deferred(
        dedicated_setup.with_school_pip_cost(1),
        dedicated_heal.with_school_pip_cost(1)
    ));
}

#[test]
fn test_death_drain_lifesteal_beats_pure_heal_when_lethal_at_critical_hp() {
    use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;

    let pack = CombatKnowledgePack::w101_default();
    let mut evaluator = CombatTurnEvaluator::new(MagicSchool::Death, 0.0);
    evaluator.max_damage_before_action = Some(100);
    let pips = CombatPips::new(0, 4, 0); // 8 Death pips (4 regular for Life Pixie)
    let mut player =
        CombatantState::new(4, "Necromancer", MagicSchool::Death, 200.0).with_max_health(1000.0); // 20% HP (< 30% emergency threshold)
    let mut enemies = vec![CombatantState::new(
        0,
        "Skeleton",
        MagicSchool::Balance,
        350.0,
    )];
    let mut hand = vec![
        CombatCardCandidate::new(0, "Pixie", MagicSchool::Life, 2, SpellCardType::HealSelf)
            .with_heal(400.0),
        CombatCardCandidate::new(
            1,
            "Scarecrow",
            MagicSchool::Death,
            7,
            SpellCardType::DamageAoE,
        )
        .with_damage(400.0),
    ];

    pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);
    assert!((hand[1].drain_ratio - 0.50).abs() < 1e-6);

    // Scarecrow wipes all enemies AND heals 200 HP -> strictly beats pure Pixie heal!
    let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);
    match decision {
        CombatDecision::PlayCard {
            spell_name,
            is_lethal,
            ..
        } => {
            assert_eq!(spell_name, "Scarecrow");
            assert!(is_lethal);
        }
        other => panic!("expected lethal lifesteal Scarecrow, got {other:?}"),
    }
}

#[test]
fn twenty_percent_prioritizes_immediate_rescue_until_the_whole_board_can_be_finished() {
    let mut evaluator =
        CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_critical_hit(1.0, 1.0);
    let heal = CombatCardCandidate::new(
        0,
        "Power Link",
        MagicSchool::Fire,
        0,
        SpellCardType::DamageSingle,
    )
    .with_damage(5.0)
    .with_heal(40.0);
    let mut dragon =
        CombatCardCandidate::new(1, "Dragon", MagicSchool::Fire, 0, SpellCardType::DamageAoE)
            .with_damage(100.0);
    dragon.periodic_damage = Some(PeriodicEffect {
        total: 300,
        rounds: 3,
    });
    let foes = [
        CombatantState::new(0, "A", MagicSchool::Ice, 100.0),
        CombatantState::new(1, "B", MagicSchool::Ice, 150.0),
    ];
    let chosen =
        |eval: &CombatTurnEvaluator, hp, hit: &CombatCardCandidate, enemies: &[CombatantState]| {
            let player =
                CombatantState::new(4, "Wizard", MagicSchool::Fire, hp).with_max_health(1000.0);
            let ranked =
                eval.evaluate_observed_options(&[heal.clone(), hit.clone()], &player, enemies);
            (ranked[0].decision.clone(), ranked[0].survival_priority)
        };
    assert_eq!(
        chosen(&evaluator, 201.0, &dragon, &foes).1,
        SurvivalPriority::Ordinary
    );
    assert_eq!(
        chosen(&evaluator, 200.0, &dragon, &foes).1,
        SurvivalPriority::ImmediateHeal(40)
    );
    evaluator.max_damage_before_action = Some(199);
    assert_eq!(
        chosen(&evaluator, 200.0, &dragon, &foes).1,
        SurvivalPriority::ImmediateHeal(40)
    );
    dragon.base_damage = 150.0;
    assert_eq!(
        chosen(&evaluator, 200.0, &dragon, &foes).1,
        SurvivalPriority::ImmediateVictory
    );
    dragon.accuracy = 0.75;
    assert_eq!(
        chosen(&evaluator, 200.0, &dragon, &foes).1,
        SurvivalPriority::ImmediateHeal(40)
    );
    dragon.accuracy = 1.0;
    evaluator.max_damage_before_action = Some(200);
    assert_eq!(
        chosen(&evaluator, 200.0, &dragon, &foes).1,
        SurvivalPriority::ImmediateHeal(40)
    );
    evaluator.max_damage_before_action = None;
    assert_eq!(
        chosen(&evaluator, 1.0, &dragon, &foes).1,
        SurvivalPriority::ImmediateHeal(40)
    );
}

#[test]
fn a_delayed_heal_and_periodic_damage_cannot_buy_immediate_survival() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let player = CombatantState::new(4, "Wizard", MagicSchool::Fire, 100.0).with_max_health(1000.0);
    let pure = CombatCardCandidate::new(
        0,
        "Direct heal",
        MagicSchool::Life,
        0,
        SpellCardType::HealSelf,
    )
    .with_heal(100.0);
    let mut delayed = pure.clone();
    delayed.slot_index = 1;
    delayed.heal_amount = 1.0;
    delayed.periodic_self_heal = Some(PeriodicEffect {
        total: 30_000,
        rounds: 3,
    });
    let enemy = CombatantState::new(1, "Enemy", MagicSchool::Ice, 100.0);
    let ranked = evaluator.evaluate_observed_options(&[delayed, pure], &player, &[enemy]);
    assert_eq!(
        ranked[0].survival_priority,
        SurvivalPriority::ImmediateHeal(100)
    );
    assert_eq!(
        ranked[1].survival_priority,
        SurvivalPriority::ImmediateHeal(1)
    );
}

#[test]
fn test_stunned_timer_guard_enemy_pip_threat_and_dynamic_cheat_rounds() {
    // 1. Stunned player immediately returns Pass
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let pips = CombatPips::new(4, 0, 0);
    let stunned_player =
        CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 1000.0).as_stunned();
    let enemy = CombatantState::new(0, "Mob", MagicSchool::Ice, 100.0);
    let hand = vec![CombatCardCandidate::new(
        0,
        "Firecat",
        MagicSchool::Fire,
        1,
        SpellCardType::DamageSingle,
    )
    .with_damage(200.0)];
    assert!(matches!(
        evaluator.evaluate_turn(&pips, &hand, &stunned_player, &[enemy.clone()]),
        CombatDecision::Pass { .. }
    ));

    // 2. Planning timer < 4.0s suppresses 4-click two-card Enchant combos
    let low_timer_eval = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_planning_timer(2.5);
    let normal_player = CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 1000.0);
    let tough_enemy = CombatantState::new(0, "Skeleton", MagicSchool::Death, 350.0);
    let enchant_hand = vec![
        CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0),
        CombatCardCandidate::new(1, "Epic", MagicSchool::Sun, 0, SpellCardType::EnchantDamage)
            .with_damage(300.0),
    ];
    let fast_opts =
        low_timer_eval.evaluate_all_options(&pips, &enchant_hand, &normal_player, &[tough_enemy]);
    assert!(
        fast_opts.iter().all(|o| o.enchant_slot_index.is_none()),
        "under <4s timer guard, 4-click enchant pairings must be suppressed"
    );

    // 3. High enemy pips + blades triggers proactive ShieldSelf even at 90% HP
    let full_ish_player =
        CombatantState::new(4, "Pyromancer", MagicSchool::Fire, 900.0).with_max_health(1000.0);
    let boss_with_8_pips = CombatantState::new(0, "Warlord", MagicSchool::Storm, 4000.0)
        .with_enemy_pips(8)
        .with_blades(vec![0.35]);
    let shield_hand = vec![
        CombatCardCandidate::new(
            0,
            "Tower Shield",
            MagicSchool::Ice,
            0,
            SpellCardType::ShieldSelf,
        )
        .with_buff(0.50),
        CombatCardCandidate::new(
            1,
            "Fireblade",
            MagicSchool::Fire,
            0,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35),
    ];
    match evaluator.evaluate_turn(&pips, &shield_hand, &full_ish_player, &[boss_with_8_pips]) {
        CombatDecision::PlayCard { spell_name, .. } => assert_eq!(spell_name, "Tower Shield"),
        other => panic!("expected proactive Tower Shield vs 8-pip bladed boss, got {other:?}"),
    }

    // 4. Dynamic RoundNumber modulo cheat toggles off on non-matching rounds
    let round_cheat = BossCheatRule::new(
        "Every 4th Round Blade Wipe",
        CheatTriggerCondition::RoundNumber {
            modulo: 4,
            offset: 0,
        },
        CheatInterruptPhase::StartOfRound,
        CheatEffect::RemoveCharms,
    )
    .with_counter_constraint(CounterConstraint::ForbidBlades);
    let cheat_boss =
        CombatantState::new(0, "Cycle Boss", MagicSchool::Death, 5000.0).with_cheat(round_cheat);
    let blade_only = vec![CombatCardCandidate::new(
        0,
        "Fireblade",
        MagicSchool::Fire,
        0,
        SpellCardType::BladeSelf,
    )
    .with_buff(0.35)];

    let eval_r2 = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_round_context(2, 1);
    let eval_r4 = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_round_context(4, 1);
    assert!(matches!(
        eval_r2.evaluate_turn(&pips, &blade_only, &normal_player, &[cheat_boss.clone()]),
        CombatDecision::PlayCard { .. }
    ));
    assert!(matches!(
        eval_r4.evaluate_turn(&pips, &blade_only, &normal_player, &[cheat_boss]),
        CombatDecision::Pass { .. }
    ));
}

#[test]
fn test_softcoded_knowledge_pack_json_overlay_merges_custom_boss_and_spell_rules() {
    use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;

    let custom_json = r#"{
        "pack_id": "w101.karamelle.overlay",
        "version": 2,
        "spell_rules": [
            {
                "spell_name": "Custom Drain Strike",
                "drain_ratio": 0.65
            }
        ],
        "boss_profiles": [
            {
                "boss_name": "Aberrant Paradox",
                "cheats": [
                    {
                        "name": "No Traps Allowed",
                        "trigger": { "RoundNumber": { "modulo": 1, "offset": 0 } },
                        "phase": "ImmediateReaction",
                        "effect": "RemoveWards",
                        "counter_constraint": "ForbidTraps"
                    }
                ]
            }
        ]
    }"#;

    let overlay: CombatKnowledgePack = serde_json::from_str(custom_json).unwrap();
    let mut pack = CombatKnowledgePack::w101_default();
    pack.merge(overlay);

    let mut evaluator = CombatTurnEvaluator::new(MagicSchool::Death, 0.0);
    let pips = CombatPips::new(4, 0, 0);
    let mut player = CombatantState::new(4, "Necromancer", MagicSchool::Death, 800.0);
    let mut enemies = vec![CombatantState::new(
        0,
        "Aberrant Paradox",
        MagicSchool::Storm,
        5000.0,
    )];
    let mut hand = vec![
        CombatCardCandidate::new(0, "Feint", MagicSchool::Death, 1, SpellCardType::TrapEnemy)
            .with_buff(0.70),
        CombatCardCandidate::new(
            1,
            "Custom Drain Strike",
            MagicSchool::Death,
            3,
            SpellCardType::DamageSingle,
        )
        .with_damage(300.0),
    ];

    pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);
    assert!((hand[1].drain_ratio - 0.65).abs() < 1e-6);
    assert_eq!(enemies[0].cheats.len(), 1);

    // Feint trap is forbidden by softcoded boss profile -> selects Custom Drain Strike
    match evaluator.evaluate_turn(&pips, &hand, &player, &enemies) {
        CombatDecision::PlayCard { spell_name, .. } => {
            assert_eq!(spell_name, "Custom Drain Strike");
        }
        other => panic!("expected Custom Drain Strike, got {other:?}"),
    }
}
