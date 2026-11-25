//! Integration tests for the Reality Runtime Primitive Ontology (`ontology.rs`).
//! Validates the 7 irreducible grammar primitives (Manifold, Entity, Affordance, Connector, Hazard, Resource, Predicate),
//! epistemic confidence gating, vertical separation invariants, and translation to GOAP WorldState.

use maelstrom_core::goap::StateValue;
use maelstrom_core::ontology::*;
use maelstrom_core::spatial_index::{EntityKind, AABB3D};

#[test]
fn test_manifold_and_entity_kinematics() {
    let bounds = AABB3D::new(-500.0, -500.0, -50.0, 500.0, 500.0, 100.0);
    let mut manifold =
        Manifold::new("OldeTown", bounds, MetricType::NavMesh3D).with_velocity_cap(25.0);

    assert_eq!(manifold.id, "OldeTown");
    assert_eq!(manifold.max_velocity, 25.0);
    assert_eq!(manifold.epoch, 1);

    manifold.increment_epoch();
    assert_eq!(manifold.epoch, 2);

    let player = Entity::new(1, "OldeTown", EntityKind::Player, (10.0, 20.0, 0.0))
        .with_velocity(5.0, 0.0, 0.0)
        .with_dimensions(4.0, 25.0);

    let pred_pos = player.predicted_position(2.0);
    assert_eq!(pred_pos, (20.0, 20.0, 0.0));

    let spatial = player.to_spatial_entity();
    assert_eq!(spatial.id, 1);
    assert_eq!(spatial.kind, EntityKind::Player);
    assert_eq!(spatial.radius, 4.0);
}

#[test]
fn test_affordance_accessibility_and_gating() {
    // Reagent affordance requiring 'X' interact at (50, 50, 0) with 3.5 radius
    let mut reagent_aff = Affordance::new(
        101,
        "OldeTown",
        AffordanceKind::InteractKey('X'),
        (50.0, 50.0, 0.0),
        3.5,
    )
    .with_parent_entity(100);

    assert!(reagent_aff.is_accessible((50.0, 52.0, 0.0))); // dist = 2.0 <= 3.5
    assert!(!reagent_aff.is_accessible((50.0, 60.0, 0.0))); // dist = 10.0 > 3.5

    reagent_aff.enabled = false;
    assert!(
        !reagent_aff.is_accessible((50.0, 50.0, 0.0)),
        "Disabled affordance must not be accessible"
    );
}

#[test]
fn test_connector_topology_jump() {
    let portal = Connector::new(
        "OldeTownToTriton",
        "OldeTown",
        "TritonAvenue",
        (120.0, -80.0, 0.0),
        (-250.0, 30.0, 5.0),
        ConnectorKind::DoorPortal,
        8.0,
    );

    assert_eq!(portal.from_manifold, "OldeTown");
    assert_eq!(portal.to_manifold, "TritonAvenue");
    assert_eq!(portal.kind, ConnectorKind::DoorPortal);
    assert!(portal.traversal_cost > 0.0);
}

#[test]
fn test_hazard_dynamic_threat_and_vertical_separation() {
    // Mob at (100, 0, 0) moving at (0, 0, 0), aggro = 25.0, repulsion = 60.0, vertical tolerance = 30.0
    let hazard = Hazard::dynamic_aggro(
        1,
        "OldeTown",
        (100.0, 0.0, 0.0),
        (0.0, 0.0, 0.0),
        25.0,
        60.0,
    );

    // Point directly inside aggro radius: lethal cost 254
    assert_eq!(hazard.evaluate_threat_cost((105.0, 0.0, 0.0), 0.0), 254);

    // Point outside repulsion radius: 0 cost
    assert_eq!(hazard.evaluate_threat_cost((170.0, 0.0, 0.0), 0.0), 0);

    // Point on overhead bridge at Z = 50.0 (delta Z = 50.0 > 30.0 vertical tolerance)
    assert_eq!(
        hazard.evaluate_threat_cost((100.0, 0.0, 50.0), 0.0),
        0,
        "Bridge elevation must isolate player from ground mob hazard"
    );
}

#[test]
fn test_resource_consumption_and_replenishment() {
    let mut mana = Resource::new("mana", 75.0, 100.0);
    assert!((mana.ratio() - 0.75).abs() < 1e-4);
    assert!(!mana.is_depleted());

    assert!(mana.consume(50.0));
    assert!((mana.current - 25.0).abs() < 1e-4);

    // Over-consumption rejected
    assert!(!mana.consume(30.0));
    assert!((mana.current - 25.0).abs() < 1e-4);

    mana.replenish(60.0);
    assert!((mana.current - 85.0).abs() < 1e-4);

    // Capped at maximum
    mana.replenish(50.0);
    assert_eq!(mana.current, 100.0);
}

#[test]
fn test_predicate_confidence_and_freshness() {
    let pred = Predicate::new("in_combat", StateValue::Bool(true), 0.95, 1000);
    assert!(pred.is_fresh(1500, 1000)); // 500ms elapsed <= 1000ms TTL -> fresh
    assert!(!pred.is_fresh(2500, 1000)); // 1500ms elapsed > 1000ms TTL -> stale
    assert!(!pred.is_fresh(500, 1000)); // Future timestamp -> rejected
}

#[test]
fn test_reality_world_model_integration_and_goap_conversion() {
    let mut world = RealityWorldModel::new();

    let bounds = AABB3D::new(-500.0, -500.0, -50.0, 500.0, 500.0, 100.0);
    world.set_active_manifold(Manifold::new("OldeTown", bounds, MetricType::NavMesh3D));

    // Add dynamic mob hazard
    world.add_hazard(Hazard::dynamic_aggro(
        1,
        "OldeTown",
        (50.0, 0.0, 0.0),
        (0.0, 0.0, 0.0),
        20.0,
        50.0,
    ));

    // Add harvest affordance
    world.add_affordance(Affordance::new(
        10,
        "OldeTown",
        AffordanceKind::InteractKey('X'),
        (10.0, 10.0, 0.0),
        3.5,
    ));

    // Add resources
    world.set_resource(Resource::new("mana", 80.0, 100.0));
    world.set_resource(Resource::new("health", 95.0, 100.0));

    // Ground predicates
    world.assert_predicate("in_combat", false, 0.99, 1000);
    world.assert_predicate("safe_from_mobs", true, 0.95, 1000);
    world.assert_predicate("active_deck_profile", "mob_aoe", 0.98, 1000);

    // Epistemic safety query: (50, 0, 0) is inside mob aggro -> unsafe
    assert!(!world.is_point_safe((50.0, 0.0, 0.0), 0.0));
    // Point at (0, 0, 0) -> safe
    assert!(world.is_point_safe((0.0, 0.0, 0.0), 0.0));

    // Affordance query from (10, 12, 0) -> distance = 2.0 <= 3.5 -> accessible
    let accessible = world.query_accessible_affordances((10.0, 12.0, 0.0));
    assert_eq!(accessible.len(), 1);
    assert_eq!(accessible[0].id, 10);

    // Convert to GOAP WorldState at t = 1200 (200ms elapsed, fresh)
    let goap_state = world.to_goap_world_state(1200, 1000);
    assert_eq!(goap_state.get_bool("in_combat"), Some(false));
    assert_eq!(goap_state.get_bool("safe_from_mobs"), Some(true));
    assert_eq!(goap_state.get_str("active_deck_profile"), Some("mob_aoe"));
    assert_eq!(goap_state.get_int("mana_ratio"), Some(80));
    assert_eq!(goap_state.get_bool("mana_depleted"), Some(false));
}

#[test]
fn test_provenance_tagging_and_versioning() {
    let mut prov = ProvenanceTag::new(
        ProvenanceOrigin::StaticWadExtract,
        "git:7842612a",
        1_000_000,
    );

    assert_eq!(prov.origin, ProvenanceOrigin::StaticWadExtract);
    assert_eq!(prov.build_hash, "git:7842612a");
    assert_eq!(prov.verification_count, 1);
    assert_eq!(prov.first_observed_epoch_ms, 1_000_000);
    assert_eq!(prov.last_verified_epoch_ms, 1_000_000);

    prov.record_verification(1_050_000);
    assert_eq!(prov.verification_count, 2);
    assert_eq!(prov.last_verified_epoch_ms, 1_050_000);
}

#[test]
fn test_entity_epistemic_decay_and_negative_evidence() {
    // Dynamic mob with 500ms TTL
    let mut mob = Entity::new(
        50,
        "TritonAvenue",
        EntityKind::DynamicMob,
        (100.0, 50.0, 0.0),
    )
    .with_ttl_ms(500);
    mob.record_observation(10_000);

    assert_eq!(mob.epistemic_state, EntityEpistemicState::Active);
    assert!(mob.is_valid_for_planning());

    // 200ms later: still active
    mob.update_decay(10_200);
    assert_eq!(mob.epistemic_state, EntityEpistemicState::Active);

    // 600ms later (100ms past TTL): dynamic mob decays to Unknown
    mob.update_decay(10_600);
    assert_eq!(mob.epistemic_state, EntityEpistemicState::Unknown);
    assert!(!mob.is_valid_for_planning());

    // Negative evidence test on reagent node
    let mut reagent = Entity::new(60, "TritonAvenue", EntityKind::Reagent, (20.0, 30.0, 0.0));
    reagent.record_observation(10_000);

    reagent.record_negative_evidence(10_500);
    assert_eq!(reagent.negative_evidence_count, 1);
    assert_eq!(reagent.epistemic_state, EntityEpistemicState::Active);

    // Second negative evidence confirms absence -> drops to Unknown
    reagent.record_negative_evidence(11_000);
    assert_eq!(reagent.negative_evidence_count, 2);
    assert_eq!(reagent.epistemic_state, EntityEpistemicState::Unknown);
}

#[test]
fn test_reagent_harvest_depletion_and_cooldown() {
    let mut reagent = Entity::new(70, "OldeTown", EntityKind::Reagent, (50.0, 50.0, 0.0));
    reagent.record_observation(10_000);

    // Harvest reagent with 60s cooldown (cooldown until 70_000ms)
    reagent.mark_depleted(70_000);
    assert!(matches!(
        reagent.epistemic_state,
        EntityEpistemicState::Depleted {
            cooldown_until_ms: 70_000
        }
    ));
    assert!(!reagent.is_valid_for_planning());

    // Check at 40_000ms (still within cooldown)
    reagent.update_decay(40_000);
    assert!(matches!(
        reagent.epistemic_state,
        EntityEpistemicState::Depleted { .. }
    ));

    // Check at 71_000ms (cooldown expired) -> transitions to Unknown
    reagent.update_decay(71_000);
    assert_eq!(reagent.epistemic_state, EntityEpistemicState::Unknown);
}

#[test]
fn test_fast_travel_connectors_and_shortcuts() {
    let home = Connector::fast_travel_home("TritonAvenue", "DormRoom", (0.0, 0.0, 0.0));
    assert_eq!(home.kind, ConnectorKind::FastTravelHome);
    assert_eq!(home.from_manifold, "TritonAvenue");
    assert_eq!(home.to_manifold, "DormRoom");
    assert_eq!(home.traversal_cost, 0.1);
    assert!(!home.bidirectional);

    let commons = Connector::fast_travel_commons("FirecatAlley", (10.0, -20.0, 0.0));
    assert_eq!(commons.kind, ConnectorKind::FastTravelCommons);
    assert_eq!(commons.to_manifold, "Commons");

    let recall = Connector::marker_recall("SunkenCity", "OldeTown", (50.0, 100.0, 5.0));
    match recall.kind {
        ConnectorKind::MarkerRecall { marker_id } => {
            assert_eq!(marker_id, "PRIMARY_MARKER");
        }
        _ => panic!("Expected MarkerRecall connector kind"),
    }
}

#[test]
fn test_multi_client_sigil_barrier_synchronization() {
    let mut barrier = MultiClientSigilBarrier::new(
        "TowerSigil",
        vec![String::from("AccountA"), String::from("AccountB")],
    );

    // Initial state: both preparing -> barrier locked
    assert!(!barrier.can_step_onto_sigil());

    // Account A ready, Account B preparing -> barrier locked
    barrier.update_client_status("AccountA", SigilClientStatus::ReadyForSigil);
    assert!(!barrier.can_step_onto_sigil());

    // Account B ready -> barrier unlocked!
    barrier.update_client_status("AccountB", SigilClientStatus::ReadyForSigil);
    assert!(barrier.can_step_onto_sigil());

    // Account A steps onto ring -> barrier remains open
    barrier.update_client_status(
        "AccountA",
        SigilClientStatus::SteppedOnSigil {
            countdown_remaining_s: 9.8,
        },
    );
    assert!(barrier.can_step_onto_sigil());
}

#[test]
fn test_tiered_graceful_degradation_ladder() {
    let mut world = RealityWorldModel::new();
    assert_eq!(world.degradation_tier, DegradationTier::Tier0FullOntology);

    // First drift fault (drift 15.0 > tolerance 5.0) -> degrades to Tier 1
    let tier1 = world.record_drift_observation(15.0, 5.0);
    assert_eq!(tier1, DegradationTier::Tier1VisualAcoustic);
    assert_eq!(world.consecutive_drift_faults, 1);

    // Second consecutive drift fault -> degrades to Tier 2 (Safe Halt)
    let tier2 = world.record_drift_observation(18.0, 5.0);
    assert_eq!(tier2, DegradationTier::Tier2SafeHalt);
    assert_eq!(world.consecutive_drift_faults, 2);

    // Clean observation resets consecutive faults and restores Tier 0
    world.degradation_tier = DegradationTier::Tier1VisualAcoustic;
    let recovered = world.record_drift_observation(2.0, 5.0);
    assert_eq!(recovered, DegradationTier::Tier0FullOntology);
    assert_eq!(world.consecutive_drift_faults, 0);
}

#[test]
fn test_zone_instance_key_preservation() {
    let bounds = AABB3D::new(-100.0, -100.0, -10.0, 100.0, 100.0, 20.0);
    let manifold = Manifold::new("Instance_001", bounds, MetricType::NavMesh3D)
        .with_zone_key("WC_GolemTower_F1", "PHASE_042")
        .with_provenance(ProvenanceTag::new(
            ProvenanceOrigin::StaticWadExtract,
            "git:abc1234",
            5000,
        ));

    assert_eq!(manifold.id, "Instance_001");
    let key = manifold.zone_key.unwrap();
    assert_eq!(key.zone_template_id, "WC_GolemTower_F1");
    assert_eq!(key.phase_tag, "PHASE_042");
    assert_eq!(
        manifold.provenance.unwrap().origin,
        ProvenanceOrigin::StaticWadExtract
    );
}

#[test]
fn test_world_hub_resolution_and_portal_hop_penalty() {
    // 1. World hub resolution from WorldHubZones.xml
    assert_eq!(resolve_world_hub("wizardcity"), "Commons");
    assert_eq!(resolve_world_hub("krokotopia"), "Oasis");
    assert_eq!(resolve_world_hub("kt"), "Oasis");
    assert_eq!(resolve_world_hub("marleybone"), "RegentsSquare");
    assert_eq!(resolve_world_hub("mooshu"), "JadePalace");
    assert_eq!(resolve_world_hub("dragonspyre"), "TheBasilica");
    assert_eq!(resolve_world_hub("celestia"), "BaseCamp");
    assert_eq!(resolve_world_hub("zafaria"), "BaobabCrossroads");
    assert_eq!(resolve_world_hub("avalon"), "Caliburn");
    assert_eq!(resolve_world_hub("azteca"), "TheZocalo");
    assert_eq!(resolve_world_hub("khrysalis"), "Bastion");
    assert_eq!(resolve_world_hub("lemuria"), "Telos");

    // 2. Dynamic fast-travel hub connector
    let hub_connector = Connector::fast_travel_hub("RoyalMuseum", "marleybone", (10.0, 20.0, 0.0));
    assert_eq!(hub_connector.to_manifold, "RegentsSquare");
    assert_eq!(hub_connector.id, "FastTravel:Hub:RegentsSquare");

    // 3. Door portal has native 50,000 unit zone-hop penalty
    let portal = Connector::door_portal(
        "Door:OldeTown_to_Triton",
        "OldeTown",
        "TritonAvenue",
        (100.0, 0.0, 0.0),
        (0.0, 0.0, 0.0),
    );
    assert_eq!(portal.traversal_cost, ZONE_BOUNDARY_HOP_PENALTY);
    assert_eq!(portal.traversal_cost, 50_000.0);
}

#[test]
fn test_client_lifecycle_state_and_native_combat_phase() {
    // 1. Client lifecycle states at GameClient + 0x215B0
    let state_in_zone = ClientLifecycleState::from_raw(6);
    assert_eq!(state_in_zone, ClientLifecycleState::InZone);
    assert!(state_in_zone.is_in_zone());
    assert!(state_in_zone.can_dispatch_gameplay());
    assert!(!state_in_zone.is_afk_disconnected());
    assert_eq!(state_in_zone.code(), 6);

    let state_afk = ClientLifecycleState::from_raw(12);
    assert_eq!(state_afk, ClientLifecycleState::AfkDisconnected);
    assert!(!state_afk.is_in_zone());
    assert!(!state_afk.can_dispatch_gameplay());
    assert!(state_afk.is_afk_disconnected());
    assert_eq!(state_afk.code(), 12);

    let state_reconnecting = ClientLifecycleState::from_raw(4);
    assert_eq!(state_reconnecting, ClientLifecycleState::Reconnecting);
    assert!(!state_reconnecting.can_dispatch_gameplay());

    // 2. Native combat phases (HandleCombatPhase and Autobot BeginBattle)
    let phase_planning = NativeCombatPhase::from_raw(2);
    assert_eq!(phase_planning, NativeCombatPhase::Planning);
    assert!(phase_planning.is_planning());
    assert_eq!(phase_planning.code(), 2);

    let phase_pre_planning = NativeCombatPhase::from_raw(1);
    assert!(!phase_pre_planning.is_planning());
    assert_eq!(phase_pre_planning.code(), 1);

    let phase_victory = NativeCombatPhase::from_raw(6);
    assert_eq!(phase_victory, NativeCombatPhase::Victory);
    assert!(!phase_victory.is_planning());
}

#[test]
fn test_client_reconnect_policy_three_retry_hard_cap() {
    // Grounded in GameClient::HandleReconnectTimeout (0x14175f5e0)
    // Client enforces strict 3 reconnect attempts at GameClient + 0x21dc0
    let mut policy = ClientReconnectPolicy::new();
    assert_eq!(policy.max_retries, 3);
    assert_eq!(policy.current_attempts, 0);
    assert!(policy.can_retry());

    // Attempt 1
    assert!(!policy.record_attempt());
    assert_eq!(policy.current_attempts, 1);
    assert!(policy.can_retry());

    // Attempt 2
    assert!(!policy.record_attempt());
    assert_eq!(policy.current_attempts, 2);
    assert!(policy.can_retry());

    // Attempt 3 -> limit exhausted! Halts timer and pops disconnect modal dialog
    assert!(policy.record_attempt());
    assert_eq!(policy.current_attempts, 3);
    assert!(!policy.can_retry());

    // Successful in-zone transition resets attempts
    policy.reset_on_success();
    assert_eq!(policy.current_attempts, 0);
    assert!(policy.can_retry());
}

#[test]
fn test_teleport_transition_spawn_offset_and_landing_position() {
    // Grounded in TeleportTransitionManager (all-matched-decompiled.c L204360) parsing TeleportTransitions.xml
    // Portal target anchor at (200.0, -150.0, 10.0)
    let door = Connector::door_portal(
        "CommonsToRavenwood",
        "WizardCity_Commons",
        "WizardCity_Ravenwood",
        (1000.0, 500.0, 25.0),
        (200.0, -150.0, 10.0),
    )
    .with_spawn_offset((45.0, 0.0, 0.0))
    .with_spawn_yaw(std::f64::consts::FRAC_PI_2);

    assert_eq!(door.spawn_offset, (45.0, 0.0, 0.0));
    assert_eq!(door.spawn_yaw, Some(std::f64::consts::FRAC_PI_2));
    // Effective landing position clears portal trigger volume
    assert_eq!(door.effective_landing_position(), (245.0, -150.0, 10.0));
}

#[test]
fn test_non_finite_or_invalid_drift_is_a_fault_not_a_clean_read() {
    for (drift, tolerance) in [
        (f64::NAN, 5.0),
        (1.0, f64::NAN),
        (f64::INFINITY, 5.0),
        (1.0, f64::INFINITY),
        (1.0, -1.0),
    ] {
        let mut world = RealityWorldModel::new();
        let tier = world.record_drift_observation(drift, tolerance);
        assert_eq!(
            tier,
            DegradationTier::Tier1VisualAcoustic,
            "{drift} vs {tolerance}"
        );
        assert_eq!(world.consecutive_drift_faults, 1);
    }
}

#[test]
fn test_nan_cannot_restore_tier0_from_tier1() {
    let mut world = RealityWorldModel::new();
    world.record_drift_observation(15.0, 5.0);
    assert_eq!(world.degradation_tier, DegradationTier::Tier1VisualAcoustic);
    let tier = world.record_drift_observation(f64::NAN, 5.0);
    assert_eq!(tier, DegradationTier::Tier2SafeHalt);
}

#[test]
fn test_tier2_is_latched_against_clean_and_single_fault_observations() {
    let mut world = RealityWorldModel::new();
    world.record_drift_observation(15.0, 5.0);
    world.record_drift_observation(15.0, 5.0);
    assert_eq!(world.degradation_tier, DegradationTier::Tier2SafeHalt);

    for _ in 0..5 {
        assert_eq!(
            world.record_drift_observation(0.0, 5.0),
            DegradationTier::Tier2SafeHalt
        );
    }
    // A single fault after clean reads must not downgrade the halt to Tier 1.
    assert_eq!(
        world.record_drift_observation(15.0, 5.0),
        DegradationTier::Tier2SafeHalt
    );
    assert_eq!(world.consecutive_drift_faults, 1);
}

#[test]
fn test_release_safe_halt_is_the_only_way_out_and_is_a_noop_elsewhere() {
    let mut world = RealityWorldModel::new();
    assert_eq!(
        world.release_safe_halt(),
        DegradationTier::Tier0FullOntology
    );

    world.record_drift_observation(15.0, 5.0);
    assert_eq!(
        world.release_safe_halt(),
        DegradationTier::Tier1VisualAcoustic
    );
    assert_eq!(world.consecutive_drift_faults, 1);

    world.record_drift_observation(15.0, 5.0);
    assert_eq!(world.degradation_tier, DegradationTier::Tier2SafeHalt);
    assert_eq!(
        world.release_safe_halt(),
        DegradationTier::Tier0FullOntology
    );
    assert_eq!(world.consecutive_drift_faults, 0);
    assert_eq!(
        world.record_drift_observation(0.0, 5.0),
        DegradationTier::Tier0FullOntology
    );
}

#[test]
fn test_fault_counter_saturates_instead_of_overflowing() {
    let mut world = RealityWorldModel::new();
    world.consecutive_drift_faults = u32::MAX;
    assert_eq!(
        world.record_drift_observation(f64::NAN, 5.0),
        DegradationTier::Tier2SafeHalt
    );
    assert_eq!(world.consecutive_drift_faults, u32::MAX);
}
