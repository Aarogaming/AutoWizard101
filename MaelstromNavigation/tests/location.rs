use maelstrom_navigation::{join_location, Pose2D, ZoneFact};

fn zone() -> ZoneFact {
    ZoneFact {
        zone: "Commons".into(),
        epoch: "epoch-1".into(),
        confidence: 0.9,
    }
}

fn pose() -> Pose2D {
    Pose2D {
        x: 10.0,
        y: 20.0,
        yaw_rad: 0.5,
        speed: 0.0,
    }
}

#[test]
fn joins_qualified_facts() {
    let location = join_location(Some(&zone()), Some(pose())).unwrap();
    assert!(location.qualified);
    assert_eq!((location.x, location.y), (10.0, 20.0));
    assert_eq!(location.zone_confidence, 0.9);
}

#[test]
fn missing_or_unqualified_facts_fail_closed() {
    let location = join_location(None, Some(pose())).unwrap();
    assert!(!location.qualified);
    let mut bad = zone();
    bad.confidence = 1.5;
    assert_eq!(
        join_location(Some(&bad), Some(pose())),
        Err("location facts must be qualified")
    );
    assert_eq!(join_location(Some(&zone()), None).unwrap().qualified, false);
}
