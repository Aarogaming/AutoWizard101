use maelstrom_w101::demonstration_pack_distiller::{
    distill_demonstration, DemonstrationDistillRequest, WalkthroughSample,
};
use maelstrom_w101::fishing_domain::{FishEntity, FishSchool, PondSurface, Vector3D};
use maelstrom_w101::minigame_and_fishing_bridge::{
    evaluate_fishing_step, evaluate_silver_chest, FishingStepDecision, FishingStepRequest,
    ShockALockClickStep, SilverChestSolvePlan, SilverChestSolveRequest,
};
use maelstrom_w101::minigame_domain::{
    CatchAKeyAction, CatchAKeyFallingItem, CatchAKeyItemKind, SilverChestPuzzleType,
};
use maelstrom_w101::silver_chest_orchestrator::{
    ShockALockState, ShockALockTile, ShockALockTileType,
};
use maelstrom_w101::world_topology_pack::{CorridorGrade, WorldTopologyPack};

#[test]
fn test_silver_chest_bfs_shock_a_lock_and_catch_a_key_bomb_evasion() {
    // 1x3 ShockALock: Source(0,0) facing East? Wait: Source base_ports = PORT_SOUTH!
    // Use 3x1 vertical grid: Source(0,0) -> Straight(1,0) rotated East/West (1 turn) -> Sink(2,0)
    let grid = vec![
        vec![ShockALockTile::new(ShockALockTileType::Source, 0, true)],
        vec![ShockALockTile::new(ShockALockTileType::Straight, 1, false)], // rotated 1 -> East|West, needs 1 click -> North|South!
        vec![ShockALockTile::new(ShockALockTileType::Sink, 0, true)],
    ];
    let state = ShockALockState::new(3, 1, grid, (0, 0), (2, 0));
    let shock_plan = evaluate_silver_chest(&SilverChestSolveRequest {
        puzzle_type: SilverChestPuzzleType::ShockALock,
        shock_a_lock: Some(state),
        ..Default::default()
    });
    assert_eq!(
        shock_plan,
        SilverChestSolvePlan::RotateShockALockTiles {
            steps: vec![ShockALockClickStep {
                row: 1,
                col: 0,
                clicks: 1,
            }],
        }
    );

    // CatchAKey: Bomb falling directly onto basket at x=0.52 (y=0.80) -> dodges MoveLeft ("A")!
    let catch_plan = evaluate_silver_chest(&SilverChestSolveRequest {
        puzzle_type: SilverChestPuzzleType::CatchAKey,
        basket_x: 0.50,
        basket_half_width: 0.08,
        falling_items: vec![
            CatchAKeyFallingItem {
                kind: CatchAKeyItemKind::Bomb,
                x: 0.53,
                y: 0.80,
                speed_y: 0.25,
            },
            CatchAKeyFallingItem {
                kind: CatchAKeyItemKind::SkeletonKey { rank: 3 },
                x: 0.55,
                y: 0.40,
                speed_y: 0.20,
            },
        ],
        ..Default::default()
    });
    assert_eq!(
        catch_plan,
        SilverChestSolvePlan::SteerCatchAKeyBasket {
            action: CatchAKeyAction::MoveLeft,
            key_to_hold: Some("A".to_string()),
        }
    );
}

#[test]
fn test_fishing_lead_cast_and_sub_150ms_goertzel_splash_strike() {
    let pond = PondSurface::commons_pond();
    let ice_fish = FishEntity::new(
        42,
        Vector3D::new(40.0, 20.0, 0.0),
        Vector3D::new(10.0, 0.0, 0.0),
    )
    .with_school(FishSchool::Ice)
    .with_rank(2);

    // Armed lure casts ahead of moving Ice fish (+X velocity -> cast_x > 40.0)
    let cast_dec = evaluate_fishing_step(&FishingStepRequest {
        now_ms: 1000.0,
        current_energy: 30,
        lure_armed: true,
        preferred_school: Some(FishSchool::Ice),
        pond: pond.clone(),
        observed_fish: vec![ice_fish],
        ..Default::default()
    });
    match cast_dec {
        FishingStepDecision::CastBobber {
            target_fish_id,
            cast_world_xyz,
        } => {
            assert_eq!(target_fish_id, Some(42));
            assert!(cast_world_xyz.0 > 65.0); // 40 + 10*0.65 + 25 = 71.5!
        }
        other => panic!("Expected CastBobber, got {other:?}"),
    }

    // Acoustic bobber splash at 2000ms observed at 2085ms -> 85ms <= 150ms SLA StrikeBobber!
    let strike_dec = evaluate_fishing_step(&FishingStepRequest {
        now_ms: 2085.0,
        waiting_for_bite: true,
        splash_cue_timestamp_ms: Some(2000.0),
        ..Default::default()
    });
    assert_eq!(
        strike_dec,
        FishingStepDecision::StrikeBobber {
            key: "SPACE".to_string(),
            reflex_latency_ms: 85.0,
            within_150ms_sla: true,
        }
    );
}

#[test]
fn test_demonstration_distiller_extracts_corridor_portal_repeatable_anchor_and_cards() {
    let overlay = WorldTopologyPack {
        pack_id: "w101.topology.taught".to_string(),
        version: 1,
        zones: Vec::new(),
        links: Vec::new(),
        anchors: Vec::new(),
    };

    let req = DemonstrationDistillRequest {
        session_name: "FirecatCerenRun".to_string(),
        raw_trace: None,
        samples: vec![
            WalkthroughSample {
                timestamp_ms: 100.0,
                zone: "OLDE_TOWN".to_string(),
                x: -300.0,
                y: -400.0,
                z: 0.0,
                key: Some("W".to_string()),
                release: false,
                ..Default::default()
            },
            WalkthroughSample {
                timestamp_ms: 500.0,
                zone: "OLDE_TOWN".to_string(),
                x: -445.0,
                y: -615.0,
                z: 0.0,
                key: Some("W".to_string()),
                release: true,
                ..Default::default()
            },
            // Cross gate into Firecat Alley -> walk 2 corridor segments -> press X at Private Ceren!
            WalkthroughSample {
                timestamp_ms: 1200.0,
                zone: "FIRECAT_ALLEY".to_string(),
                x: 20.0,
                y: -50.0,
                z: 0.0,
                key: Some("W".to_string()),
                release: false,
                ..Default::default()
            },
            WalkthroughSample {
                timestamp_ms: 1700.0,
                zone: "FIRECAT_ALLEY".to_string(),
                x: 110.0,
                y: -180.0,
                z: 0.0,
                key: Some("W".to_string()),
                release: true,
                ..Default::default()
            },
            WalkthroughSample {
                timestamp_ms: 1800.0,
                zone: "FIRECAT_ALLEY".to_string(),
                x: 110.0,
                y: -180.0,
                z: 0.0,
                key: Some("W".to_string()),
                release: false,
                ..Default::default()
            },
            WalkthroughSample {
                timestamp_ms: 2300.0,
                zone: "FIRECAT_ALLEY".to_string(),
                x: 235.0,
                y: -340.0,
                z: 5.0,
                key: Some("W".to_string()),
                release: true,
                ..Default::default()
            },
            WalkthroughSample {
                timestamp_ms: 2450.0,
                zone: "FIRECAT_ALLEY".to_string(),
                x: 240.0,
                y: -345.0,
                z: 5.0,
                key: Some("X".to_string()),
                release: false,
                prompt_text: Some("Talk to Private Ceren".to_string()),
                is_sigil: false,
                ..Default::default()
            },
        ],
    };

    let out = distill_demonstration(overlay, &req);
    assert_eq!(out.portal_links_distilled, 1);
    assert_eq!(out.anchors_distilled, 1);
    assert!(!out.synthesized_cards.is_empty());

    let mut merged = WorldTopologyPack::w101_default();
    merged.merge(out.updated_topology_pack);

    let ceren = merged
        .find_anchor("Private Ceren", Some("FIRECAT_ALLEY"))
        .expect("Distilled anchor must resolve in FIRECAT_ALLEY");
    assert_eq!(ceren.evidence_grade, CorridorGrade::Repeatable);
    assert_eq!(ceren.corridor_waypoints, vec![(110.0, -180.0, 0.0)]);
}
