//! W101 combat thresholds come from `games/w101/combat_policy.json`, not from numbers repeated
//! in Rust: the turn evaluator's heal floors, the flee floor and the quest autopilot gates.

use maelstrom_w101::combat_session_orchestrator::CombatOrchestratorConfig;
use maelstrom_w101::combat_turn_evaluator::{
    CombatHealthPolicy, CombatTurnEvaluator, MagicSchool, PACK_COMBAT_POLICY,
};
use maelstrom_w101::quest_combat_autopilot::AutopilotPolicy;

fn pack(pointer: &str) -> f64 {
    let doc: serde_json::Value = serde_json::from_str(PACK_COMBAT_POLICY).expect("pack json");
    doc.pointer(pointer)
        .and_then(serde_json::Value::as_f64)
        .expect(pointer)
}

#[test]
fn evaluator_heal_floors_are_the_pack_policy() {
    let e = CombatTurnEvaluator::new(MagicSchool::Fire, 1.0);
    assert_eq!(
        e.health_policy,
        CombatHealthPolicy::from_pack_policy(PACK_COMBAT_POLICY).expect("pack")
    );
    assert_eq!(
        e.health_policy.emergency_health_ratio,
        pack("/combat_policy/emergency_health_ratio")
    );
    assert_eq!(
        e.health_policy.pressured_incoming_pressure,
        pack("/combat_policy/pressured_incoming_pressure")
    );
    let missing = r#"{ "combat_policy": { "emergency_health_ratio": 0.2 } }"#;
    assert!(CombatHealthPolicy::from_pack_policy(missing).is_err());
}

#[test]
fn flee_floor_is_the_pack_policy() {
    assert_eq!(
        CombatOrchestratorConfig::default().flee_health_threshold,
        pack("/combat_policy/flee_health_ratio")
    );
}

#[test]
fn autopilot_gates_are_the_pack_policy() {
    let p = AutopilotPolicy::default();
    assert_eq!(
        p.low_health_ratio,
        pack("/autopilot_policy/low_health_ratio")
    );
    assert_eq!(p.low_mana_ratio, pack("/autopilot_policy/low_mana_ratio"));
    assert_eq!(
        p.reagent_mob_safety_buffer,
        pack("/autopilot_policy/reagent_mob_safety_buffer")
    );
    assert_eq!(
        p.cantrip_chest_max_distance,
        pack("/autopilot_policy/cantrip_chest_max_distance")
    );
    assert_eq!(
        p.side_activity_energy_ratio,
        pack("/autopilot_policy/side_activity_energy_ratio")
    );
    // A stored policy that omits a gate takes the pack's value, not a Rust constant.
    let partial: AutopilotPolicy = serde_json::from_str(r#"{ "low_mana_ratio": 0.5 }"#).unwrap();
    assert_eq!(partial.low_health_ratio, p.low_health_ratio);
    assert_eq!(partial.low_mana_ratio, 0.5);
}
