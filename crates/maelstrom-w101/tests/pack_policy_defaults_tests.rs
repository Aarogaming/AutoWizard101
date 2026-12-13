//! The W101 gardening, bazaar and fishing defaults come from the pack files, not from numbers
//! repeated in Rust, and a malformed policy is refused rather than half-read.

use maelstrom_w101::bazaar_and_crafting_orchestrator::BazaarPolicy;
use maelstrom_w101::fishing_session_orchestrator::{
    FishingOrchestratorConfig, PACK_FISHING_CATALOG,
};
use maelstrom_w101::gardening_session_orchestrator::{GardeningPolicy, PACK_GARDEN_BAZAAR_CATALOG};

fn pack_number(raw: &str, pointer: &str) -> f64 {
    let doc: serde_json::Value = serde_json::from_str(raw).expect("pack json");
    doc.pointer(pointer)
        .and_then(serde_json::Value::as_f64)
        .expect(pointer)
}

#[test]
fn gardening_defaults_are_the_pack_policy() {
    let p = GardeningPolicy::default();
    assert_eq!(
        GardeningPolicy::from_pack_policy(PACK_GARDEN_BAZAAR_CATALOG).expect("pack"),
        p
    );
    assert_eq!(
        f64::from(p.min_energy_reserve),
        pack_number(
            PACK_GARDEN_BAZAAR_CATALOG,
            "/gardening_policy/min_energy_reserve"
        )
    );
    let missing = r#"{ "gardening_policy": { "min_energy_reserve": 10 } }"#;
    assert!(GardeningPolicy::from_pack_policy(missing).is_err());
}

#[test]
fn bazaar_defaults_are_the_pack_policy() {
    let p = BazaarPolicy::default();
    assert_eq!(
        BazaarPolicy::from_pack_policy(PACK_GARDEN_BAZAAR_CATALOG).expect("pack"),
        p
    );
    assert_eq!(
        f64::from(p.max_gold_cap),
        pack_number(PACK_GARDEN_BAZAAR_CATALOG, "/bazaar_policy/max_gold_cap")
    );
    let fractional = r#"{ "bazaar_policy": { "min_gold_reserve": 1.5, "max_gold_cap": 1,
        "max_reagent_stockpile": 1, "max_batch_size": 1 } }"#;
    assert!(BazaarPolicy::from_pack_policy(fractional).is_err());
}

#[test]
fn fishing_energy_floor_is_the_pack_policy() {
    assert_eq!(
        f64::from(FishingOrchestratorConfig::default().min_energy_threshold),
        pack_number(PACK_FISHING_CATALOG, "/fishing_policy/min_energy_reserve")
    );
}

#[test]
fn engine_and_progression_floors_are_the_pack_policy() {
    use maelstrom_w101::autonomous_game_engine::AutonomousEngineConfig;
    use maelstrom_w101::progression_supervisor::ProgressionConfig;
    use maelstrom_w101::vitals_recovery_manager::PACK_VITALS_POLICY;
    let e = AutonomousEngineConfig::default();
    assert_eq!(
        e.min_safe_health_ratio,
        pack_number(PACK_VITALS_POLICY, "/vitals_policy/min_safe_health_ratio")
    );
    assert_eq!(
        e.min_safe_mana_ratio,
        pack_number(
            PACK_VITALS_POLICY,
            "/vitals_policy/min_safe_secondary_ratio"
        )
    );
    let p = ProgressionConfig::default();
    for (got, key) in [
        (p.min_safe_health_ratio, "min_safe_health_ratio"),
        (p.min_safe_mana_ratio, "min_safe_mana_ratio"),
        (p.backpack_cleanup_ratio, "backpack_cleanup_ratio"),
        (p.gold_sink_ratio, "gold_sink_ratio"),
    ] {
        assert_eq!(
            got,
            pack_number(PACK_VITALS_POLICY, &format!("/progression_policy/{key}")),
            "{key}"
        );
    }
}
