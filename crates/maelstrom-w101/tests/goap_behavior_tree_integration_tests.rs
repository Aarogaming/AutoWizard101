//! Integration test for GOAP (generic, `maelstrom-core`) feeding the W101 canonical
//! behavior tree's blackboard. Split out of `maelstrom-core`'s `goap_tests.rs` as part of
//! the G8 core/domain split: GOAP itself stays generic, this coordination test is W101-specific.

use maelstrom_core::behavior_tree::{BtNode, BtStatus};
use maelstrom_core::goap::*;
use maelstrom_w101::behavior_tree_w101::{build_w101_canonical_tree, W101Blackboard};

#[test]
fn test_integration_goap_feeds_behavior_tree_blackboard() {
    let planner = GoapPlanner::default();

    let mut current = WorldState::new();
    current.set("at", "Commons");

    let mut goal = WorldState::new();
    goal.set("at", "Ravenwood");

    let actions = vec![GoapAction::new("WalkToRavenwoodTunnel", 10.0)
        .require("at", "Commons")
        .effect("at", "Ravenwood")];

    let plan = planner.plan(&current, &goal, &actions).unwrap();
    assert_eq!(plan.len(), 1);

    // Feed GOAP planned action into Behavior Tree Blackboard
    let mut bb = W101Blackboard::new();
    bb.active_goal = Some(plan[0].name.clone());
    bb.active_waypoints = vec![(150.0, 200.0, 0.0)];

    let mut tree = build_w101_canonical_tree();
    let status = tree.tick(&mut bb);

    assert_eq!(status, BtStatus::Running);
    assert_eq!(
        bb.proposal_channel.as_deref(),
        Some("PROPOSAL:StepWaypoint"),
        "Behavior tree must execute navigation step for GOAP-directed action"
    );
}
