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
            round: Some(2),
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

fn party_advice(
    s: &CombatCoachSnapshot,
    allies: &[CombatCoachParticipant],
    slots: &[usize],
) -> Option<maelstrom_w101::combat_coach::CombatCoachSuggestion> {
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
}

#[test]
fn reviewed_ally_heal_requires_a_legal_turn_and_preserves_caster_recovery() {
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
    let allies = core::slice::from_ref(&ally);
    assert!(party_advice(&snapshot, allies, &[]).is_none());
    let advice = party_advice(&snapshot, allies, &[3]).unwrap();
    assert_eq!(advice.target, CombatCoachTarget::Ally("teammate".into()));
    assert!(!advice.is_current(&snapshot, 4_100));
    let mut other = ally.clone();
    other.subject_id = "other".into();
    other.model.pedestal_index = 6;
    other.model.current_health = 125.0;
    for roster in [[ally.clone(), other.clone()], [other, ally.clone()]] {
        assert_eq!(
            party_advice(&snapshot, &roster, &[3]).unwrap().target,
            advice.target
        );
    }
    let mut urgent = enemy("urgent", 6, 250.0);
    urgent.model.max_health = 1000.0;
    let mut critical = enemy("critical", 5, 20.0);
    critical.model.max_health = 100.0;
    // The urgent ally can use 100 HP, the critical ally can use only 80.
    assert_eq!(
        party_advice(&snapshot, &[urgent, critical], &[3])
            .unwrap()
            .target,
        CombatCoachTarget::Ally("critical".into())
    );
    let mut duplicate = ally.clone();
    duplicate.subject_id = snapshot.player.subject_id.clone();
    assert!(party_advice(&snapshot, &[duplicate], &[3]).is_none());
    snapshot.player.model.current_health = 10.0;
    assert_eq!(
        party_advice(&snapshot, allies, &[3]).unwrap().target,
        CombatCoachTarget::Caster(snapshot.player.subject_id.clone())
    );
    snapshot.player.model.current_health = snapshot.player.model.max_health;
    snapshot.player.model.is_stunned = true;
    assert!(party_advice(&snapshot, allies, &[3]).is_none());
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
    assert!(party_advice(&snapshot, allies, &[3]).is_none());
}

#[test]
fn team_triage_defers_plain_setup_at_the_caster_health_thresholds() {
    let mut s = snapshot();
    let setup =
        CombatCardCandidate::new(3, "Setup", MagicSchool::Fire, 0, SpellCardType::BladeSelf)
            .with_buff(0.35);
    let heal = CombatCardCandidate::from_unpriced_observation(
        4,
        "Mend",
        MagicSchool::Life,
        SpellCardType::HealSelf,
    )
    .with_heal(100.0);
    s.hand[0].model = setup.clone();
    s.hand.push(CombatCoachCard {
        subject_id: "heal-copy".into(),
        enabled: true,
        model: heal,
    });
    let mut ally = enemy("teammate", 5, 200.0);
    ally.model.max_health = 1000.0;
    for kind in [SpellCardType::BladeSelf, SpellCardType::TrapEnemy] {
        s.hand[0].model.card_type = kind;
        for (hp, pips, rescue) in [
            (200.0, 0, true),
            (201.0, 0, false),
            (400.0, 5, false),
            (400.0, 6, true),
            (401.0, 6, false),
            (0.0, 7, false),
        ] {
            ally.model.current_health = hp;
            s.enemies[0].model.enemy_effective_pips = pips;
            let advice = party_advice(&s, core::slice::from_ref(&ally), &[4]).unwrap();
            assert_eq!(
                advice.target == CombatCoachTarget::Ally("teammate".into()),
                rescue,
                "{kind:?}, {hp}, {pips}"
            );
            if rescue {
                assert_eq!(advice.card_subject_id, "heal-copy");
                assert!(advice.rationale.contains("defer Setup"));
            }
        }
    }
    ally.model.current_health = 1.0;
    let allies = core::slice::from_ref(&ally);
    // Real damage, defensive casts and compound effects keep their existing decisions.
    for protected in [
        snapshot().hand[0].model.clone(),
        CombatCardCandidate::new(3, "Ward", MagicSchool::Fire, 0, SpellCardType::ShieldSelf)
            .with_buff(0.5),
        setup.clone().as_aura(),
        setup.clone().as_global(),
        setup.with_heal(25.0),
    ] {
        s.hand[0].model = protected;
        let baseline = party_advice(&s, &[], &[]).unwrap();
        assert_eq!(party_advice(&s, allies, &[4]), Some(baseline));
    }
}

#[test]
fn hides_the_suggestion_when_the_observation_or_turn_changes() {
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let mut snapshot = snapshot();
    let suggestion = suggest_card(&evaluator, &snapshot, 4_100).unwrap();
    assert!(suggestion.is_current(&snapshot, 5_500));
    assert!(!suggestion.is_current(&snapshot, 5_501));
    assert!(suggest_card(&evaluator, &snapshot, 3_999).is_none());
    snapshot.context.round = Some(3);
    assert!(!suggestion.is_current(&snapshot, 4_100));
    snapshot.context.round = Some(2);
    snapshot.card_selected = true;
    assert!(!suggestion.is_current(&snapshot, 4_100));
    assert!(suggest_card(&evaluator, &snapshot, 4_100).is_none());
}

#[test]
fn only_saved_hand_advice_can_omit_the_round() {
    use maelstrom_w101::combat_coach::{suggest_observed_card, CombatCoachView};
    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 0.0);
    let mut snapshot = snapshot();
    snapshot.context.round = None;
    let view = CombatCoachView {
        context: &snapshot.context,
        planning: true,
        card_selected: false,
        player: &snapshot.player,
        enemies: &snapshot.enemies,
        hand: &snapshot.hand,
    };
    let suggestion = suggest_observed_card(&evaluator, &view, 4_100).unwrap();
    assert_eq!(suggestion.context.round, None);
    assert!(!suggestion.is_current(&snapshot, 4_100));
    assert!(suggest_observed_card(&evaluator, &view, 5_501).is_none());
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
    }))
    .unwrap();
    let first = profile
        .evaluator_for(&eval, &hand, Some(&digest), ProfileMode::Bound)
        .unwrap();
    let advice = suggest_card(&first, &hand, 4000).unwrap();
    assert_eq!(advice.card_subject_id, "spell-copy-7");
    assert!((advice.estimated_damage - 153.0).abs() < 1e-9);
    assert!(profile
        .evaluator_for(&eval, &hand, None, ProfileMode::Bound)
        .is_err());
    assert!(profile
        .evaluator_for(&eval, &hand, Some(&"b".repeat(64)), ProfileMode::Bound)
        .is_err());
    profile.wizard_id = Some("other wizard".into());
    assert!(profile
        .evaluator_for(&eval, &hand, Some(&digest), ProfileMode::Bound)
        .is_err());
    let row = profile.schools.get_mut(&MagicSchool::Life).unwrap();
    row.damage_percent = Some(100);
    let alternate = profile
        .evaluator_for(&eval, &hand, None, ProfileMode::WhatIf)
        .unwrap();
    let advice = suggest_card(&alternate, &hand, 4000).unwrap();
    assert_eq!(advice.card_subject_id, "spell-copy-8");
    assert!((advice.estimated_damage - 160.0).abs() < 1e-9);
    profile.schools.remove(&MagicSchool::Life);
    assert!(profile
        .evaluator_for(&eval, &hand, None, ProfileMode::WhatIf)
        .is_err());
}
