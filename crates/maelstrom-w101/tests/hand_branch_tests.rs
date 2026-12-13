use maelstrom_w101::combat_turn_evaluator::*;

fn area(slot: usize, cost: u32, damage: f64) -> CombatCardCandidate {
    CombatCardCandidate::new(
        slot,
        "Area hit",
        MagicSchool::Fire,
        cost,
        SpellCardType::DamageAoE,
    )
    .with_damage(damage)
}

#[test]
fn compares_all_affordable_area_cards_with_no_round_input() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let player = CombatantState::new(4, "Player", MagicSchool::Fire, 500.0);
    let enemies = [
        CombatantState::new(0, "Boss", MagicSchool::Ice, 300.0),
        CombatantState::new(1, "Minion", MagicSchool::Ice, 100.0),
    ];
    let hand = [area(0, 2, 80.0), area(1, 5, 500.0), area(2, 3, 120.0)];
    assert!(matches!(
        evaluator.evaluate_turn(&CombatPips::new(3, 0, 0), &hand, &player, &enemies),
        CombatDecision::PlayCard {
            slot_index: 2,
            is_lethal: true,
            ..
        }
    ));
}

#[test]
fn caps_each_possible_hit_before_weighting_it() {
    let cap = BossCheatRule::new(
        "Cap",
        CheatTriggerCondition::PlayerCount { count: 1 },
        CheatInterruptPhase::PassiveAura,
        CheatEffect::RemoveWards,
    )
    .with_counter_constraint(CounterConstraint::CapDamagePerHit(120.0));
    let target = CombatantState::new(0, "Boss", MagicSchool::Ice, 300.0).with_cheat(cap);
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0).with_critical_hit(0.5, 1.0);
    assert_eq!(
        evaluator.estimate_damage(&area(0, 2, 100.0), &[], &target),
        110.0
    );
}
