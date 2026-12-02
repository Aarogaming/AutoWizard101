use maelstrom_navigation::*;

const BUILD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn route() -> Route {
    Route {
        id: "route-1".into(),
        game_id: "wizard101".into(),
        build_sha256: BUILD.into(),
        grade: EvidenceGrade::Candidate,
        source: "saved-plan".into(),
        waypoints: vec![
            Waypoint {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                clearance: 25.0,
            },
            Waypoint {
                x: 100.0,
                y: 0.0,
                z: 0.0,
                clearance: 25.0,
            },
        ],
    }
}

#[test]
fn route_contract_replaces_the_three_waypoint_shapes() {
    let route = route();
    assert!(route.validate().is_ok());
    assert_eq!(
        Waypoint::from_2d(&[(1.0, 2.0)]),
        vec![Waypoint::new(1.0, 2.0)]
    );
    assert_eq!(route_legs(&route).unwrap().len(), 2);
    let mut bad = route;
    bad.build_sha256 = "short".into();
    assert_eq!(
        bad.validate(),
        Err("route needs a 64-character hex build digest")
    );
}

#[test]
fn direction_field_is_shared_and_fail_closed() {
    let influence = DirectionInfluence {
        id: "hazard".into(),
        heading: std::f64::consts::FRAC_PI_2,
        weight: 1.0,
        confidence: 0.8,
        source: "saved-detection".into(),
    };
    let resolution = DirectionField::resolve(
        0.0,
        std::slice::from_ref(&influence),
        DirectionFieldOptions::default(),
        None,
    )
    .unwrap();
    assert!(resolution.heading.is_finite());
    assert!(resolution.rationale.contains(&"hazard".to_string()));
    let bad = DirectionInfluence {
        confidence: 1.5,
        ..influence
    };
    assert_eq!(
        DirectionField::resolve(0.0, &[bad], DirectionFieldOptions::default(), None),
        Err("influences must be qualified")
    );
}

#[test]
fn moving_hazards_become_repulsive_influences() {
    let obstacle = VelocityObstacle {
        id: "mob".into(),
        x: 100.0,
        y: 10.0,
        vx: -100.0,
        vy: 0.0,
        radius: 80.0,
        confidence: 1.0,
        source: "saved-detection".into(),
    };
    let influences = velocity_influences(0.0, 0.0, 0.0, 0.0, &[obstacle], 4000.0, 2.0).unwrap();
    assert_eq!(influences.len(), 1);
    assert!(influences[0].heading.is_finite());
    assert_eq!(
        velocity_influences(0.0, 0.0, 0.0, 0.0, &[], 0.0, 2.0),
        Err("invalid influence budgets")
    );
}

#[test]
fn steering_uses_one_corridor_speed_clamp() {
    let command = PurePursuit::default()
        .update(
            Pose2D {
                x: 0.0,
                y: 0.0,
                yaw_rad: 0.0,
                speed: 0.0,
            },
            &route(),
        )
        .unwrap();
    assert_eq!(command.forward, 1.0);
    assert!(command.speed <= 24.75);
    assert!(command.turn.abs() <= 1.0);
}

#[test]
fn arrival_needs_two_fresh_observations() {
    let contract = ArrivalContract {
        kind: ArrivalKind::Coordinate,
        target_id: "target".into(),
        zone: "zone".into(),
        epoch: "epoch".into(),
        required_prompt: None,
    };
    let observation = ArrivalObservation {
        kind: ArrivalKind::Coordinate,
        target_id: "target".into(),
        zone: "zone".into(),
        epoch: "epoch".into(),
        prompt: None,
        loading: false,
        input_released: true,
        fresh: true,
    };
    assert!(
        !evaluate_arrival(&contract, &[observation.clone()])
            .unwrap()
            .arrived
    );
    assert!(
        evaluate_arrival(&contract, &[observation.clone(), observation])
            .unwrap()
            .arrived
    );
}

#[test]
fn planner_and_connectors_fail_closed() {
    let mut graph = ZoneGraph::default();
    graph.add("a", "b");
    graph.add("b", "c");
    assert_eq!(
        graph.shortest_path("a", "c"),
        Some(vec!["a".into(), "b".into(), "c".into()])
    );
    assert_eq!(graph.shortest_path("c", "a"), None);
    let candidate = ConnectorCandidate {
        id: "c1".into(),
        grade: EvidenceGrade::Candidate,
        cost: 3.0,
    };
    assert_eq!(
        choose_connector(&[candidate.clone()]).unwrap(),
        Some("c1".into())
    );
    let repeatable = ConnectorCandidate {
        id: "r1".into(),
        grade: EvidenceGrade::Repeatable,
        cost: 10.0,
    };
    assert_eq!(
        choose_connector(&[candidate, repeatable]).unwrap(),
        Some("r1".into())
    );
    let unknown = ConnectorCandidate {
        id: "x".into(),
        grade: EvidenceGrade::Unknown,
        cost: 1.0,
    };
    assert_eq!(
        choose_connector(&[unknown]),
        Err("connector candidate is not qualified")
    );
}

#[test]
fn moving_target_steering_leads_kalman_velocity_and_clamps_corridor() {
    let pose = Pose2D {
        x: 0.0,
        y: 0.0,
        yaw_rad: 0.0,
        speed: 0.0,
    };
    // Target currently straight ahead at (80, 0) but moving +Y at 200 units/s.
    let target = MovingTargetState {
        x: 80.0,
        y: 0.0,
        vx: 0.0,
        vy: 200.0,
        confidence: 0.90,
    };
    let zero_lead = PurePursuit::default()
        .update_moving_target(pose, target, 0.0, 25.0)
        .unwrap();
    assert!(zero_lead.turn.abs() < 1e-6);

    let two_frame_lead = PurePursuit::default()
        .update_moving_target(pose, target, 0.10, 25.0)
        .unwrap();
    assert!(
        two_frame_lead.turn > 0.15,
        "2-frame lead must steer left toward predicted +Y intercept, got {}",
        two_frame_lead.turn
    );
    assert!(two_frame_lead.speed <= 24.75);

    let bad = MovingTargetState {
        confidence: 1.5,
        ..target
    };
    assert_eq!(
        PurePursuit::default().update_moving_target(pose, bad, 0.05, 25.0),
        Err("invalid moving target state")
    );
}
