use maelstrom_w101::navigation_conductor::{
    DetourBookmark, FastTravelActionKind, GuidanceTier, NavigationConductor, NavigationLegRequest,
    ObservedCollectibleNode, ObservedStreetMob, PlannedNavigationLeg, StallRecoveryAction,
};
use maelstrom_w101::quest_objective_executor::MobEngagementPolicy;
use maelstrom_w101::world_topology_pack::{CorridorGrade, WorldTopologyPack, ZoneTransitionKind};

#[test]
fn test_multi_world_shortest_path_and_spiral_door_routing() {
    let pack = WorldTopologyPack::w101_default();

    // Triton Avenue -> Olde Town -> Shopping District -> Commons -> Ravenwood -> World Tree -> Arcanum
    let (hops, cost) = pack
        .shortest_zone_path("WizardCity/WC_Streets/WC_Triton", "Arcanum", &[])
        .expect("route to Arcanum must resolve");
    assert_eq!(hops.len(), 6);
    assert!(cost > 0.0);
    assert_eq!(hops[0].from_zone, "TRITON_AVENUE");
    assert_eq!(hops[0].to_zone, "OLDE_TOWN");
    assert_eq!(hops.last().unwrap().to_zone, "ARCANUM");
    assert_eq!(
        hops.last().unwrap().transition_kind,
        ZoneTransitionKind::WorldGateSpiralDoor
    );
}

#[test]
fn test_pre_detour_mark_and_commons_recall_then_return_to_bookmark() {
    let pack = WorldTopologyPack::w101_default();

    // 1. Wizard is questing deep in Triton Avenue and needs to divert to Bazaar for inventory cleanup!
    let detour_req = NavigationLegRequest {
        current_zone: "TRITON_AVENUE".to_string(),
        current_x: 820.0,
        current_y: -110.0,
        current_z: 20.0,
        goal_zone: "BAZAAR".to_string(),
        goal_target: "Elik Silverfist".to_string(),
        is_maintenance_detour: true,
        mana_ratio: 0.75,
        commons_teleport_ready: true,
        ..Default::default()
    };

    let leg1 = NavigationConductor::plan_next_leg(&pack, &detour_req);
    let saved_bookmark = match leg1 {
        PlannedNavigationLeg::ExecuteFastTravel {
            action,
            place_mark_first,
            bookmark_to_push,
            expected_destination_zone,
            ..
        } => {
            assert_eq!(action, FastTravelActionKind::RecallToCommons);
            assert!(
                place_mark_first,
                "must place a Location Mark before leaving Triton Avenue"
            );
            assert_eq!(expected_destination_zone, "COMMONS");
            bookmark_to_push.expect("must push DetourBookmark")
        }
        other => panic!("expected RecallToCommons with mark, got {other:?}"),
    };
    assert_eq!(saved_bookmark.origin_zone, "TRITON_AVENUE");
    assert!(saved_bookmark.mark_placed);

    // 2. Once Bazaar cleanup finishes, returning_from_detour pops RecallToMark straight back to Triton Avenue!
    let return_req = NavigationLegRequest {
        current_zone: "BAZAAR".to_string(),
        goal_zone: "TRITON_AVENUE".to_string(),
        goal_target: "Duncan Grimwater".to_string(),
        returning_from_detour: true,
        active_bookmark: Some(saved_bookmark),
        ..Default::default()
    };

    match NavigationConductor::plan_next_leg(&pack, &return_req) {
        PlannedNavigationLeg::ExecuteFastTravel {
            action,
            place_mark_first,
            expected_destination_zone,
            ..
        } => {
            assert_eq!(action, FastTravelActionKind::RecallToMark);
            assert!(!place_mark_first);
            assert_eq!(expected_destination_zone, "TRITON_AVENUE");
        }
        other => panic!("expected RecallToMark back to Triton Avenue, got {other:?}"),
    }
}

#[test]
fn test_three_tier_guidance_sidewalk_vs_arrow_distill_vs_opportunistic_collectible() {
    let mut pack = WorldTopologyPack::w101_default();

    // Tier 1: Lady Oriel in Unicorn Way uses safe sidewalk_waypoints when EvadeAll is active
    let tier1_req = NavigationLegRequest {
        current_zone: "UNICORN_WAY".to_string(),
        goal_zone: "UNICORN_WAY".to_string(),
        goal_target: "Lady Oriel".to_string(),
        seek_combat_mobs: false,
        vitals_safe: true,
        ..Default::default()
    };
    match NavigationConductor::plan_next_leg(&pack, &tier1_req) {
        PlannedNavigationLeg::ApproachInZoneTarget {
            guidance_tier,
            waypoints,
            engagement_policy,
            distill_anchor_on_arrival,
            ..
        } => {
            assert_eq!(guidance_tier, GuidanceTier::Tier1CertifiedCorridor);
            assert_eq!(engagement_policy, MobEngagementPolicy::EvadeAll);
            assert!(!distill_anchor_on_arrival);
            // Sidewalk waypoint y=-145.0 used instead of center-street y=-80.0!
            assert_eq!(waypoints[0], (300.0, -145.0, 0.0));
        }
        other => panic!("expected Tier-1 sidewalk approach, got {other:?}"),
    }

    // Tier 2: Unmapped NPC in Krokotopia Oasis follows Quest Guide Arrow with mob repulsion and flags auto-distill!
    let tier2_req = NavigationLegRequest {
        current_zone: "KROKOTOPIA_OASIS".to_string(),
        current_x: 0.0,
        current_y: 0.0,
        goal_zone: "KROKOTOPIA_OASIS".to_string(),
        goal_target: "Assistanteneh".to_string(),
        quest_arrow_active: true,
        quest_arrow_heading_rad: Some(0.0), // Due +X
        nearby_mobs: vec![ObservedStreetMob {
            name: "Sand Stalker".to_string(),
            x: 30.0,
            y: -15.0, // Slightly right of +X -> deflects +Y!
            threat_radius: 45.0,
        }],
        ..Default::default()
    };
    match NavigationConductor::plan_next_leg(&pack, &tier2_req) {
        PlannedNavigationLeg::ApproachInZoneTarget {
            guidance_tier,
            waypoints,
            distill_anchor_on_arrival,
            ..
        } => {
            assert_eq!(guidance_tier, GuidanceTier::Tier2QuestArrowServo);
            assert!(distill_anchor_on_arrival);
            assert!(waypoints[0].0 > 20.0);
            assert!(
                waypoints[0].1 > 0.0,
                "mob repulsion must deflect trajectory away from -Y mob: {:?}",
                waypoints[0]
            );
        }
        other => panic!("expected Tier-2 arrow servo, got {other:?}"),
    }

    // Auto-distill arrived anchor into pack -> next visit upgrades automatically to Tier 1!
    let distilled = NavigationConductor::distill_arrived_anchor(
        "KROKOTOPIA_OASIS",
        "Assistanteneh",
        410.0,
        95.0,
        0.0,
        Some("Assistanteneh"),
        false,
    );
    pack.upsert_distilled_anchor(distilled);
    match NavigationConductor::plan_next_leg(&pack, &tier2_req) {
        PlannedNavigationLeg::ApproachInZoneTarget {
            guidance_tier,
            distill_anchor_on_arrival,
            waypoints,
            ..
        } => {
            assert_eq!(guidance_tier, GuidanceTier::Tier1CertifiedCorridor);
            assert!(!distill_anchor_on_arrival);
            assert_eq!(waypoints.last().copied(), Some((410.0, 95.0, 0.0)));
        }
        other => panic!("expected upgraded Tier-1 anchor after distillation, got {other:?}"),
    }

    // Tier 3: Nearby `Find` quest collectible intercepts before general walking
    let tier3_req = NavigationLegRequest {
        current_zone: "UNICORN_WAY".to_string(),
        goal_zone: "UNICORN_WAY".to_string(),
        goal_target: "Lady Oriel".to_string(),
        nearby_collectibles: vec![ObservedCollectibleNode {
            label: "Iron Butterfly".to_string(),
            x: 120.0,
            y: -40.0,
            z: 0.0,
            is_quest_find_target: true,
        }],
        ..Default::default()
    };
    assert!(matches!(
        NavigationConductor::plan_next_leg(&pack, &tier3_req),
        PlannedNavigationLeg::CollectOpportunisticNode {
            guidance_tier: GuidanceTier::Tier3OpportunisticCollectible,
            ..
        }
    ));
}

#[test]
fn test_three_stage_stall_ladder_and_blocked_edge_rerouting() {
    let pack = WorldTopologyPack::w101_default();

    let mut req = NavigationLegRequest {
        current_zone: "COMMONS".to_string(),
        goal_zone: "OLDE_TOWN".to_string(),
        commons_teleport_ready: false,
        home_teleport_ready: true,
        active_bookmark: Some(DetourBookmark {
            origin_zone: "TRITON_AVENUE".to_string(),
            mark_placed: true,
            ..Default::default()
        }),
        consecutive_stalls: 1,
        ..Default::default()
    };

    // Stall #1 -> Stage 1 reverse + turn
    assert!(matches!(
        NavigationConductor::plan_next_leg(&pack, &req),
        PlannedNavigationLeg::ExecuteStallRecovery {
            recovery: StallRecoveryAction::Stage1ReverseAndTurn { .. },
            corridor_receipt: None,
            ..
        }
    ));

    // Stall #2 -> Stage 2 lateral 28u bypass
    req.consecutive_stalls = 2;
    assert!(matches!(
        NavigationConductor::plan_next_leg(&pack, &req),
        PlannedNavigationLeg::ExecuteStallRecovery {
            recovery: StallRecoveryAction::Stage2LateralBypassWaypoint { .. },
            corridor_receipt: None,
            ..
        }
    ));

    // Stall #3 -> Stage 3 blocks edge, emits CorridorGrade::Blocked receipt, and recommends RecallToMark!
    req.consecutive_stalls = 3;
    match NavigationConductor::plan_next_leg(&pack, &req) {
        PlannedNavigationLeg::ExecuteStallRecovery {
            recovery:
                StallRecoveryAction::Stage3BlockEdgeAndReset {
                    blocked_from,
                    blocked_to,
                    recommended_fast_travel,
                },
            corridor_receipt: Some(receipt),
            ..
        } => {
            assert_eq!(blocked_from, "COMMONS");
            assert_eq!(blocked_to, "OLDE_TOWN");
            assert_eq!(
                recommended_fast_travel,
                Some(FastTravelActionKind::RecallToMark)
            );
            assert_eq!(receipt.grade, CorridorGrade::Blocked);
        }
        other => panic!("expected Stage-3 block and reset, got {other:?}"),
    }
}
