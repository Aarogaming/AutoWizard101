use maelstrom_w101::combat_coach::{
    suggest_card, CombatCoachCard, CombatCoachContext, CombatCoachParticipant, CombatCoachSnapshot,
    CombatCoachTarget,
};
use maelstrom_w101::combat_turn_evaluator::{
    CombatCardCandidate, CombatPips, CombatTurnEvaluator, CombatantState, MagicSchool,
    SpellCardType,
};

fn enemy(subject: &str, seat: usize, health: f64) -> CombatCoachParticipant {
    CombatCoachParticipant {
        subject_id: subject.into(),
        model: CombatantState::new(seat, "Same Name", MagicSchool::Ice, health),
    }
}

fn snapshot() -> CombatCoachSnapshot {
    CombatCoachSnapshot {
        context: CombatCoachContext {
            snapshot_id: "observation-19".into(),
            wizard_id: "wizard-a".into(),
            encounter_id: "encounter-a".into(),
            round: 2,
            observed_ms: 4_000,
        },
        planning: true,
        card_selected: false,
        player: CombatCoachParticipant {
            subject_id: "caster-seat".into(),
            model: CombatantState::new(4, "Fire Wizard", MagicSchool::Fire, 450.0),
        },
        enemies: vec![enemy("enemy-a", 0, 300.0), enemy("enemy-b", 2, 100.0)],
        hand: vec![CombatCoachCard {
            subject_id: "spell-copy-7".into(),
            enabled: true,
            model: CombatCardCandidate::new(
                3,
                "Attack",
                MagicSchool::Fire,
                1,
                SpellCardType::DamageSingle,
            )
            .with_damage(150.0),
        }],
        pips: CombatPips::new(1, 0, 0),
    }
}

#[test]
fn suggests_a_stable_card_and_target_when_enemies_share_names() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let mut snapshot = snapshot();
    let suggestion = suggest_card(&evaluator, &snapshot, 4_100).unwrap();
    assert_eq!(suggestion.card_subject_id, "spell-copy-7");
    assert_eq!(
        suggestion.target,
        CombatCoachTarget::Enemy("enemy-b".into())
    );
    assert!(suggestion.modeled_finisher);
    snapshot.enemies.reverse();
    assert_eq!(suggest_card(&evaluator, &snapshot, 4_100), Some(suggestion));
}

#[test]
fn hides_the_suggestion_when_the_observation_or_turn_changes() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let mut snapshot = snapshot();
    let suggestion = suggest_card(&evaluator, &snapshot, 4_100).unwrap();
    assert!(suggestion.is_current(&snapshot, 5_500));
    assert!(!suggestion.is_current(&snapshot, 5_501));
    assert!(suggest_card(&evaluator, &snapshot, 3_999).is_none());
    snapshot.context.round += 1;
    assert!(!suggestion.is_current(&snapshot, 4_100));
    snapshot.context.round -= 1;
    snapshot.card_selected = true;
    assert!(!suggestion.is_current(&snapshot, 4_100));
    assert!(suggest_card(&evaluator, &snapshot, 4_100).is_none());
}

#[test]
fn ambiguous_or_unavailable_cards_produce_no_suggestion() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let mut snapshot = snapshot();
    let mut duplicate = snapshot.hand[0].clone();
    duplicate.subject_id = "different-id-same-slot".into();
    snapshot.hand.push(duplicate);
    assert!(suggest_card(&evaluator, &snapshot, 4_100).is_none());
    snapshot.hand.pop();
    snapshot.enemies[1].subject_id = snapshot.enemies[0].subject_id.clone();
    assert!(suggest_card(&evaluator, &snapshot, 4_100).is_none());
    snapshot.enemies[1].subject_id = "enemy-b".into();
    snapshot.hand[0].enabled = false;
    assert!(suggest_card(&evaluator, &snapshot, 4_100).is_none());
    snapshot.hand[0].enabled = true;
    snapshot.pips.regular_pips = 0;
    assert!(suggest_card(&evaluator, &snapshot, 4_100).is_none());
}

#[test]
fn an_area_spell_has_no_fabricated_pedestal_target() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let mut snapshot = snapshot();
    snapshot.enemies[0].model.pedestal_index = 1;
    snapshot.hand[0].model.card_type = SpellCardType::DamageAoE;
    let suggestion = suggest_card(&evaluator, &snapshot, 4_100).unwrap();
    assert_eq!(suggestion.target, CombatCoachTarget::AllEnemies);
}
