use maelstrom_w101::combat_coach::{
    suggest_card, suggest_observed_party_card, CombatCoachCard, CombatCoachContext,
    CombatCoachParticipant, CombatCoachSnapshot, CombatCoachTarget, CombatCoachView,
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
fn reviewed_ally_heal_can_replace_a_voluntary_pass_only() {
    use maelstrom_w101::combat_turn_evaluator::{
        BossCheatRule, CheatEffect, CheatInterruptPhase, CheatTriggerCondition, CounterConstraint,
    };
    let mut snapshot = snapshot();
    snapshot.hand[0].model = CombatCardCandidate::from_unpriced_observation(
        3,
        "Mend",
        MagicSchool::Life,
        SpellCardType::HealSelf,
    )
    .with_heal(100.0);
    let ally = CombatCoachParticipant {
        subject_id: "teammate".into(),
        model: CombatantState::new(5, "Same Name", MagicSchool::Life, 5.0).with_max_health(200.0),
    };
    let advise = |s: &CombatCoachSnapshot, allies: &[CombatCoachParticipant], slots: &[usize]| {
        let view = CombatCoachView {
            context: &s.context,
            planning: s.planning,
            card_selected: s.card_selected,
            player: &s.player,
            enemies: &s.enemies,
            hand: &s.hand,
        };
        suggest_observed_party_card(
            &CombatTurnEvaluator::new(MagicSchool::Fire, 0.0),
            &view,
            4_100,
            allies,
            slots,
        )
    };
    let allies = core::slice::from_ref(&ally);
    assert!(advise(&snapshot, allies, &[]).is_none());
    let advice = advise(&snapshot, allies, &[3]).unwrap();
    assert_eq!(advice.target, CombatCoachTarget::Ally("teammate".into()));
    assert!(!advice.is_current(&snapshot, 4_100));
    let mut other = ally.clone();
    other.subject_id = "other".into();
    other.model.pedestal_index = 6;
    other.model.current_health = 125.0;
    for roster in [[ally.clone(), other.clone()], [other, ally.clone()]] {
        assert_eq!(
            advise(&snapshot, &roster, &[3]).unwrap().target,
            advice.target
        );
    }
    let mut duplicate = ally.clone();
    duplicate.subject_id = snapshot.player.subject_id.clone();
    assert!(advise(&snapshot, &[duplicate], &[3]).is_none());
    snapshot.player.model.current_health = 10.0;
    assert_eq!(
        advise(&snapshot, allies, &[3]).unwrap().target,
        CombatCoachTarget::Caster(snapshot.player.subject_id.clone())
    );
    snapshot.player.model.current_health = snapshot.player.model.max_health;
    snapshot.player.model.is_stunned = true;
    assert!(advise(&snapshot, allies, &[3]).is_none());
    snapshot.player.model.is_stunned = false;
    snapshot.enemies[0].model.cheats.push(
        BossCheatRule::new(
            "Healing restriction",
            CheatTriggerCondition::SpellCastType(SpellCardType::HealSelf),
            CheatInterruptPhase::ImmediateReaction,
            CheatEffect::CastSpell {
                spell_name: "Counter".into(),
                target_pedestal: 4,
            },
        )
        .with_counter_constraint(CounterConstraint::ForbidHealing),
    );
    assert!(advise(&snapshot, allies, &[3]).is_none());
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

#[test]
fn profile_uses_the_spell_school_and_replaces_aggregate_gear_stats() {
    use maelstrom_w101::combat_coach::profile::{CombatProfile, ProfileMode};
    let mut hand = snapshot();
    hand.enemies.truncate(1);
    hand.enemies[0].model.school_resistance = 0.30;
    hand.hand[0].model.base_damage = 100.0;
    let mut life = hand.hand[0].clone();
    life.model.school = MagicSchool::Life;
    life.model.slot_index = 4;
    life.model.name = "Second attack".into();
    life.subject_id = "spell-copy-8".into();
    hand.hand.push(life);
    let eval = CombatTurnEvaluator::new(MagicSchool::Fire, 1.0).with_pierce(0.8);
    let digest = "a".repeat(64);
    let mut profile: CombatProfile = serde_json::from_value(serde_json::json!({
        "wizard_id": "wizard-a", "gear_id": digest, "schools": {
            "Fire": {"damage_percent":80, "armor_piercing_percent":15},
            "Life": {"damage_percent":10, "armor_piercing_percent":10, "critical_rating":106}
        }
    })).unwrap();
    let first = profile.evaluator_for(&eval, &hand, Some(&digest), ProfileMode::Bound).unwrap();
    let advice = suggest_card(&first, &hand, 4000).unwrap();
    assert_eq!(advice.card_subject_id, "spell-copy-7");
    assert!((advice.estimated_damage - 153.0).abs() < 1e-9);
    assert!(profile.evaluator_for(&eval, &hand, None, ProfileMode::Bound).is_err());
    assert!(profile.evaluator_for(&eval, &hand, Some(&"b".repeat(64)), ProfileMode::Bound).is_err());
    profile.wizard_id = Some("other wizard".into());
    assert!(profile.evaluator_for(&eval, &hand, Some(&digest), ProfileMode::Bound).is_err());
    let row = profile.schools.get_mut(&MagicSchool::Life).unwrap();
    row.damage_percent = Some(100);
    let alternate = profile.evaluator_for(&eval, &hand, None, ProfileMode::WhatIf).unwrap();
    let advice = suggest_card(&alternate, &hand, 4000).unwrap();
    assert_eq!(advice.card_subject_id, "spell-copy-8");
    assert!((advice.estimated_damage - 160.0).abs() < 1e-9);
    profile.schools.remove(&MagicSchool::Life);
    assert!(profile.evaluator_for(&eval, &hand, None, ProfileMode::WhatIf).is_err());
}
