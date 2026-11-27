use maelstrom_navigation::{
    build_influences, AttractionTarget, VelocityObstacle, WorldInfluenceInput,
};

fn obstacle() -> VelocityObstacle {
    VelocityObstacle {
        id: "mob".into(),
        x: 100.0,
        y: 10.0,
        vx: -100.0,
        vy: 0.0,
        radius: 80.0,
        confidence: 1.0,
        source: "saved-detection".into(),
    }
}

fn input() -> WorldInfluenceInput {
    WorldInfluenceInput {
        obstacles: vec![obstacle()],
        attractions: vec![AttractionTarget {
            id: "reagent".into(),
            x: 300.0,
            y: 0.0,
            strength: 0.8,
            source: "saved-observation".into(),
            confidence: 1.0,
        }],
        own_x: 0.0,
        own_y: 0.0,
        own_vx: 0.0,
        own_vy: 0.0,
        horizon_ms: 4000.0,
        maximum_avoidance_weight: 2.0,
        maximum_attraction_weight: 1.0,
    }
}

#[test]
fn builds_avoidance_and_attraction_channels() {
    let result = build_influences(&input()).unwrap();
    assert_eq!(result.len(), 2);
    assert!(result.iter().any(|item| item.source == "saved-detection"));
    assert!(result.iter().any(|item| item.source == "saved-observation"));
    assert!(result
        .iter()
        .all(|item| (0.0..=1.0).contains(&item.confidence)));
}

#[test]
fn unqualified_candidates_fail_closed() {
    let mut invalid = input();
    invalid.horizon_ms = 0.0;
    assert_eq!(build_influences(&invalid), Err("invalid influence budgets"));
    let mut invalid = input();
    invalid.attractions[0].strength = -1.0;
    assert_eq!(
        build_influences(&invalid),
        Err("attraction targets must be qualified")
    );
}
