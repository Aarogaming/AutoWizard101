//! Navigation phase 5 parity: offline replay of the same neutral route used by the C# phase 4
//! test. No client, window, hook or input — only the pure orchestrator and injected poses.

use maelstrom_core::costmap::Vec2D;
use maelstrom_core::dispatch_supervisor::{DispatchSupervisor, OperatingMode};
use maelstrom_core::steering::Pose2D;
use maelstrom_w101::navigation_session_orchestrator::{
    MobHazard, NavigationOrchestratorConfig, NavigationPhase, NavigationSessionOrchestrator,
};

fn supervisor() -> DispatchSupervisor {
    let mut value = DispatchSupervisor::new(OperatingMode::Normal);
    value.start(0.0);
    value
}

#[test]
fn neutral_route_replay_arrives_like_the_csharp_follower() {
    let mut orchestrator =
        NavigationSessionOrchestrator::new(NavigationOrchestratorConfig::default());
    orchestrator.set_path(vec![Vec2D::new(0.0, 0.0), Vec2D::new(100.0, 0.0)], 0.0);
    let gate = supervisor();

    let first = orchestrator.step(
        100.0,
        &Pose2D::from_degrees(0.0, 0.0, 0.0),
        false,
        &[],
        &gate,
        true,
    );
    let middle = orchestrator.step(
        200.0,
        &Pose2D::from_degrees(50.0, 0.0, 0.0),
        false,
        &[],
        &gate,
        true,
    );
    let last = orchestrator.step(
        300.0,
        &Pose2D::from_degrees(100.0, 0.0, 0.0),
        false,
        &[],
        &gate,
        true,
    );

    println!(
        "M3-RUST-NAV phases={}/{}/{} indices={}/{}/{} arrived={}",
        first.phase as u8,
        middle.phase as u8,
        last.phase as u8,
        first.current_waypoint_index,
        middle.current_waypoint_index,
        last.current_waypoint_index,
        last.is_arrived
    );
    assert_eq!(last.phase, NavigationPhase::Arrived);
    assert!(last.is_arrived);
    assert!(orchestrator.is_arrived());
}

#[test]
fn combat_preemption_stops_movement_without_input_authority() {
    let mut orchestrator =
        NavigationSessionOrchestrator::new(NavigationOrchestratorConfig::default());
    orchestrator.set_path(vec![Vec2D::new(0.0, 0.0), Vec2D::new(100.0, 0.0)], 0.0);
    let gate = supervisor();
    let step = orchestrator.step(
        100.0,
        &Pose2D::from_degrees(0.0, 0.0, 0.0),
        true,
        &[],
        &gate,
        true,
    );
    assert_eq!(step.phase, NavigationPhase::InterruptedByCombat);
    assert!(step.steering_command.is_none());
}

#[test]
fn mob_hazard_is_qualified_data_not_a_movement_command() {
    let hazard = MobHazard::new(10.0, 0.0, 5.0);
    assert_eq!(hazard.radius, 5.0);
    let mut orchestrator =
        NavigationSessionOrchestrator::new(NavigationOrchestratorConfig::default());
    orchestrator.set_path(vec![Vec2D::new(0.0, 0.0), Vec2D::new(100.0, 0.0)], 0.0);
    let gate = supervisor();
    let step = orchestrator.step(
        100.0,
        &Pose2D::from_degrees(0.0, 0.0, 0.0),
        false,
        &[hazard],
        &gate,
        true,
    );
    // A hazard changes the phase, but it is still only an input proposal from the orchestrator.
    assert_eq!(step.phase, NavigationPhase::EvadingHazard);
}
