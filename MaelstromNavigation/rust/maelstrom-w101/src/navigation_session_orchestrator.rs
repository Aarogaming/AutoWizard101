//! `navigation_session_orchestrator`: World navigation, waypoint tracking, and obstacle avoidance controller.
//!
//! Bridges high-level pathfinding waypoints with real-time `PurePursuitController` steering
//! and `LocomotionStreamer` keyboard actuation (`W`, `A`, `S`, `D`).
//!
//! Enforces critical runtime safety invariants:
//! 1. Immediate Combat Interruption: The instant combat is detected, all locomotion is halted
//!    and all pressed keys are unconditionally released (`KeyUp`), handing control to combat.
//! 2. Zero Runaway / Stuck Keys: All keystrokes are gated by `DispatchSupervisor`; loading screens,
//!    focus loss, or human takeover immediately release all movement keys.
//! 3. Odometry Watchdog: Snags on world geometry or invisible walls trigger automatic unstuck
//!    maneuvers (reverse `S` and turn `A`/`D` pulses) instead of spinning indefinitely.
//! 4. Dynamic Mob Avoidance: Steers around roaming hostile patrol mobs to prevent accidental duel circle pulls.

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::costmap::Vec2D;
use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::locomotion_streamer::{LocomotionKey, LocomotionStep, LocomotionStreamer};
use maelstrom_core::steering::{Pose2D, PurePursuitController, SteeringCommand};
use maelstrom_core::InputEvent;

/// Operational phase of the navigation session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavigationPhase {
    /// No destination assigned; stationary.
    Idle,
    /// Actively tracking waypoints towards destination.
    Navigating,
    /// Deflecting trajectory to evade a roaming hostile mob.
    EvadingHazard,
    /// Character is snagged on geometry; executing unstuck recovery maneuver.
    RecoveringStall,
    /// Destination waypoint reached within arrival tolerance.
    Arrived,
    /// Navigation interrupted by entering a duel circle or combat UI appearance.
    InterruptedByCombat,
}

/// Configuration parameters for the navigation session orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavigationOrchestratorConfig {
    /// Pure pursuit lookahead distance in world units (default: 30.0).
    pub lookahead_distance: f64,
    /// Proximity to a waypoint to consider it reached (default: 15.0).
    pub waypoint_tolerance: f64,
    /// Distance to hostile mobs at which avoidance deflection activates (default: 45.0).
    pub hazard_threat_radius: f64,
    /// Time in ms of forward effort with minimal progress before stall is declared (default: 1500.0).
    pub stall_detection_ms: f64,
    /// Minimum distance in world units the character must move during stall window (default: 5.0).
    pub stall_min_progress_units: f64,
}

impl Default for NavigationOrchestratorConfig {
    fn default() -> Self {
        Self {
            lookahead_distance: 30.0,
            waypoint_tolerance: 15.0,
            hazard_threat_radius: 45.0,
            stall_detection_ms: 1500.0,
            stall_min_progress_units: 5.0,
        }
    }
}

/// Summary result of a navigation orchestration step.
#[derive(Debug, Clone, PartialEq)]
pub struct NavigationStepResult {
    pub phase: NavigationPhase,
    pub current_waypoint_index: usize,
    pub total_waypoints: usize,
    pub events: Vec<InputEvent>,
    pub is_arrived: bool,
    pub steering_command: Option<SteeringCommand>,
}

/// Dynamic hostile mob hazard representation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobHazard {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
}

impl MobHazard {
    pub const fn new(x: f64, y: f64, radius: f64) -> Self {
        Self { x, y, radius }
    }
}

/// Autonomous navigation and path tracking orchestrator.
#[derive(Debug)]
pub struct NavigationSessionOrchestrator {
    config: NavigationOrchestratorConfig,
    controller: PurePursuitController,
    streamer: LocomotionStreamer,
    waypoints: Vec<Vec2D>,
    current_waypoint_idx: usize,
    phase: NavigationPhase,
    last_pose: Option<Pose2D>,
    stall_window_start_ms: f64,
    stall_window_start_pos: Option<Vec2D>,
    unstuck_until_ms: f64,
}

impl NavigationSessionOrchestrator {
    /// Creates a new `NavigationSessionOrchestrator`.
    pub fn new(config: NavigationOrchestratorConfig) -> Self {
        let controller =
            PurePursuitController::new(config.lookahead_distance, 3.0, config.waypoint_tolerance);
        let streamer = LocomotionStreamer::new();

        Self {
            config,
            controller,
            streamer,
            waypoints: Vec::new(),
            current_waypoint_idx: 0,
            phase: NavigationPhase::Idle,
            last_pose: None,
            stall_window_start_ms: 0.0,
            stall_window_start_pos: None,
            unstuck_until_ms: 0.0,
        }
    }

    /// Sets a new path of waypoints to follow and transitions to `Navigating`.
    pub fn set_path(&mut self, waypoints: Vec<Vec2D>, now_ms: f64) {
        self.streamer.cancel();
        self.waypoints = waypoints;
        self.current_waypoint_idx = 0;
        self.stall_window_start_ms = now_ms;
        self.stall_window_start_pos = None;
        self.unstuck_until_ms = 0.0;

        if self.waypoints.is_empty() {
            self.phase = NavigationPhase::Idle;
        } else {
            self.phase = NavigationPhase::Navigating;
        }
    }

    /// Advances the navigation orchestration cycle by clock time `now_ms`.
    pub fn step(
        &mut self,
        now_ms: f64,
        current_pose: &Pose2D,
        in_combat: bool,
        hazards: &[MobHazard],
        supervisor: &DispatchSupervisor,
        is_verified: bool,
    ) -> NavigationStepResult {
        let mut events = Vec::new();

        // 1. Critical Invariant: Combat Preemption
        if in_combat {
            if self.phase != NavigationPhase::InterruptedByCombat {
                events.extend(self.streamer.emergency_release_all());
                self.phase = NavigationPhase::InterruptedByCombat;
            }
            return NavigationStepResult {
                phase: self.phase,
                current_waypoint_index: self.current_waypoint_idx,
                total_waypoints: self.waypoints.len(),
                events,
                is_arrived: false,
                steering_command: None,
            };
        }

        // Return from combat interruption back to navigation
        if self.phase == NavigationPhase::InterruptedByCombat {
            if !self.waypoints.is_empty() && self.current_waypoint_idx < self.waypoints.len() {
                self.phase = NavigationPhase::Navigating;
                self.stall_window_start_ms = now_ms;
                self.stall_window_start_pos = Some(current_pose.to_vec2d());
            } else {
                self.phase = NavigationPhase::Idle;
            }
        }

        if self.phase == NavigationPhase::Idle || self.waypoints.is_empty() {
            return NavigationStepResult {
                phase: self.phase,
                current_waypoint_index: 0,
                total_waypoints: self.waypoints.len(),
                events,
                is_arrived: false,
                steering_command: None,
            };
        }

        self.last_pose = Some(*current_pose);

        // 2. Waypoint progress and arrival evaluation
        while self.current_waypoint_idx < self.waypoints.len() {
            let target = &self.waypoints[self.current_waypoint_idx];
            let dist = current_pose.distance_to(target);
            if dist <= self.config.waypoint_tolerance {
                self.current_waypoint_idx += 1;
                // Reset stall progress monitor upon reaching waypoint
                self.stall_window_start_ms = now_ms;
                self.stall_window_start_pos = Some(current_pose.to_vec2d());
            } else {
                break;
            }
        }

        if self.current_waypoint_idx >= self.waypoints.len() {
            events.extend(self.streamer.cancel());
            self.phase = NavigationPhase::Arrived;
            return NavigationStepResult {
                phase: self.phase,
                current_waypoint_index: self.waypoints.len(),
                total_waypoints: self.waypoints.len(),
                events,
                is_arrived: true,
                steering_command: Some(SteeringCommand::arrived()),
            };
        }

        // 3. Unstuck recovery timer evaluation
        if self.phase == NavigationPhase::RecoveringStall {
            if now_ms < self.unstuck_until_ms {
                // Continue stepping active unstuck pulse
                let step_res = self.streamer.step(now_ms, supervisor, is_verified, false);
                if let LocomotionStep::Events(step_events) = step_res {
                    events.extend(step_events);
                }
                return NavigationStepResult {
                    phase: self.phase,
                    current_waypoint_index: self.current_waypoint_idx,
                    total_waypoints: self.waypoints.len(),
                    events,
                    is_arrived: false,
                    steering_command: None,
                };
            } else {
                // Recovery pulse finished; resume normal path tracking
                self.phase = NavigationPhase::Navigating;
                self.stall_window_start_ms = now_ms;
                self.stall_window_start_pos = Some(current_pose.to_vec2d());
            }
        }

        // 4. Odometry Watchdog Stall Detection
        if self.stall_window_start_pos.is_none() {
            self.stall_window_start_pos = Some(current_pose.to_vec2d());
            self.stall_window_start_ms = now_ms;
        }

        let elapsed_stall_ms = now_ms - self.stall_window_start_ms;
        if elapsed_stall_ms >= self.config.stall_detection_ms {
            let start_pos = self.stall_window_start_pos.unwrap();
            let moved = current_pose.distance_to(&start_pos);

            if moved < self.config.stall_min_progress_units {
                // Character is snagged on geometry! Initiate unstuck recovery
                events.extend(self.streamer.cancel());
                self.phase = NavigationPhase::RecoveringStall;
                self.unstuck_until_ms = now_ms + 600.0; // 600ms recovery window

                // Pulse backward 'S' for 400ms and turn 'D' for 300ms
                self.streamer.queue_key_pulse(LocomotionKey::Reverse, 400);
                self.streamer.queue_key_pulse(LocomotionKey::TurnRight, 300);

                let step_res = self.streamer.step(now_ms, supervisor, is_verified, false);
                if let LocomotionStep::Events(step_events) = step_res {
                    events.extend(step_events);
                }

                return NavigationStepResult {
                    phase: self.phase,
                    current_waypoint_index: self.current_waypoint_idx,
                    total_waypoints: self.waypoints.len(),
                    events,
                    is_arrived: false,
                    steering_command: None,
                };
            } else {
                // Progress is healthy; advance stall monitor window
                self.stall_window_start_ms = now_ms;
                self.stall_window_start_pos = Some(current_pose.to_vec2d());
            }
        }

        // 5. Compute base steering command towards target waypoint
        let active_path = &self.waypoints[self.current_waypoint_idx..];
        let mut cmd = self.controller.compute_steering(current_pose, active_path);

        // 6. Dynamic Mob Hazard Avoidance Deflection
        let mut hazard_detected = false;
        for hazard in hazards {
            let dx = hazard.x - current_pose.x;
            let dy = hazard.y - current_pose.y;
            let dist = (dx * dx + dy * dy).sqrt();

            if dist < self.config.hazard_threat_radius + hazard.radius {
                hazard_detected = true;
                // Compute cross product to determine which side mob is on
                let heading_dx = current_pose.yaw_rad.cos();
                let heading_dy = current_pose.yaw_rad.sin();
                let cross = heading_dx * dy - heading_dy * dx;

                if cross >= 0.0 {
                    // Mob is to character's left -> deflect right
                    cmd.turn_right_pulse_ms = cmd.turn_right_pulse_ms.max(120);
                    cmd.turn_left_pulse_ms = 0;
                } else {
                    // Mob is to character's right -> deflect left
                    cmd.turn_left_pulse_ms = cmd.turn_left_pulse_ms.max(120);
                    cmd.turn_right_pulse_ms = 0;
                }
                break;
            }
        }

        if hazard_detected {
            self.phase = NavigationPhase::EvadingHazard;
        } else {
            self.phase = NavigationPhase::Navigating;
        }

        // 7. Load steering command into locomotion streamer and advance
        let _ = self.streamer.load_steering_command(&cmd);
        let step_res = self.streamer.step(now_ms, supervisor, is_verified, false);
        if let LocomotionStep::Events(step_events) = step_res {
            events.extend(step_events);
        }

        NavigationStepResult {
            phase: self.phase,
            current_waypoint_index: self.current_waypoint_idx,
            total_waypoints: self.waypoints.len(),
            events,
            is_arrived: false,
            steering_command: Some(cmd),
        }
    }

    /// Cancels active navigation and releases all held locomotion keys.
    pub fn cancel(&mut self) -> Vec<InputEvent> {
        let events = self.streamer.emergency_release_all();
        self.waypoints.clear();
        self.current_waypoint_idx = 0;
        self.phase = NavigationPhase::Idle;
        events
    }

    #[inline]
    pub fn phase(&self) -> NavigationPhase {
        self.phase
    }

    #[inline]
    pub fn current_waypoint_index(&self) -> usize {
        self.current_waypoint_idx
    }

    #[inline]
    pub fn is_arrived(&self) -> bool {
        self.phase == NavigationPhase::Arrived
    }

    #[inline]
    pub fn config(&self) -> &NavigationOrchestratorConfig {
        &self.config
    }

    #[inline]
    pub fn waypoints(&self) -> &[Vec2D] {
        &self.waypoints
    }

    #[inline]
    pub fn total_waypoints(&self) -> usize {
        self.waypoints.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    fn setup_test_supervisor() -> DispatchSupervisor {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor
    }

    #[test]
    fn test_navigation_initialization_and_idle() {
        let orchestrator =
            NavigationSessionOrchestrator::new(NavigationOrchestratorConfig::default());
        assert_eq!(orchestrator.phase(), NavigationPhase::Idle);
        assert_eq!(orchestrator.current_waypoint_index(), 0);
        assert!(!orchestrator.is_arrived());
    }

    #[test]
    fn test_set_path_and_waypoint_advancement() {
        let supervisor = setup_test_supervisor();
        let mut orchestrator =
            NavigationSessionOrchestrator::new(NavigationOrchestratorConfig::default());

        let path = vec![
            Vec2D::new(0.0, 50.0),
            Vec2D::new(0.0, 100.0),
            Vec2D::new(0.0, 150.0),
        ];
        orchestrator.set_path(path, 0.0);
        assert_eq!(orchestrator.phase(), NavigationPhase::Navigating);

        // Character at (0, 0), facing North (π/2)
        let pose0 = Pose2D::from_degrees(0.0, 0.0, 90.0);
        let step0 = orchestrator.step(0.0, &pose0, false, &[], &supervisor, true);
        assert_eq!(step0.phase, NavigationPhase::Navigating);
        assert_eq!(step0.current_waypoint_index, 0);
        assert!(!step0.events.is_empty());

        // Character arrives near waypoint 0 (dist < 15.0)
        let pose1 = Pose2D::from_degrees(0.0, 48.0, 90.0);
        let step1 = orchestrator.step(100.0, &pose1, false, &[], &supervisor, true);
        assert_eq!(step1.current_waypoint_index, 1);

        // Character arrives near waypoint 1
        let pose2 = Pose2D::from_degrees(0.0, 96.0, 90.0);
        let step2 = orchestrator.step(200.0, &pose2, false, &[], &supervisor, true);
        assert_eq!(step2.current_waypoint_index, 2);

        // Character arrives at final waypoint 2 -> Arrived!
        let pose3 = Pose2D::from_degrees(0.0, 148.0, 90.0);
        let step3 = orchestrator.step(300.0, &pose3, false, &[], &supervisor, true);
        assert_eq!(step3.phase, NavigationPhase::Arrived);
        assert!(step3.is_arrived);
        assert!(orchestrator.is_arrived());
    }

    #[test]
    fn test_combat_interruption_releases_all_keys() {
        let supervisor = setup_test_supervisor();
        let mut orchestrator =
            NavigationSessionOrchestrator::new(NavigationOrchestratorConfig::default());

        let path = vec![Vec2D::new(100.0, 100.0)];
        orchestrator.set_path(path, 0.0);

        let pose = Pose2D::from_degrees(0.0, 0.0, 45.0);
        let step_nav = orchestrator.step(0.0, &pose, false, &[], &supervisor, true);
        assert_eq!(step_nav.phase, NavigationPhase::Navigating);

        // Combat entered!
        let step_combat = orchestrator.step(50.0, &pose, true, &[], &supervisor, true);
        assert_eq!(step_combat.phase, NavigationPhase::InterruptedByCombat);
        // Emergency key releases must be emitted
        assert!(!step_combat.events.is_empty());
        assert!(step_combat
            .events
            .iter()
            .any(|e| matches!(e, InputEvent::KeyUp { .. })));
    }

    #[test]
    fn test_odometry_watchdog_unstuck_trigger() {
        let supervisor = setup_test_supervisor();
        let mut orchestrator =
            NavigationSessionOrchestrator::new(NavigationOrchestratorConfig::default());

        let path = vec![Vec2D::new(0.0, 100.0)];
        orchestrator.set_path(path, 0.0);

        // Character stationary at (0, 0)
        let pose = Pose2D::from_degrees(0.0, 0.0, 90.0);
        let _ = orchestrator.step(0.0, &pose, false, &[], &supervisor, true);

        // 1600ms elapsed without moving (stall threshold is 1500ms)
        let step_stalled = orchestrator.step(1600.0, &pose, false, &[], &supervisor, true);
        assert_eq!(step_stalled.phase, NavigationPhase::RecoveringStall);

        // Recovery maneuver should pulse Reverse ('S': 0x53) and TurnRight ('D': 0x44)
        assert!(step_stalled
            .events
            .iter()
            .any(|e| matches!(e, InputEvent::KeyDown { key_code: 0x53 })));
    }

    #[test]
    fn test_dynamic_hazard_deflection() {
        let supervisor = setup_test_supervisor();
        let mut orchestrator =
            NavigationSessionOrchestrator::new(NavigationOrchestratorConfig::default());

        let path = vec![Vec2D::new(0.0, 100.0)];
        orchestrator.set_path(path, 0.0);

        // Character at (0, 0) heading North (+Y, 90 deg)
        let pose = Pose2D::from_degrees(0.0, 0.0, 90.0);

        // Hostile mob at (-10.0, 20.0), directly on left side of forward path
        let hazards = vec![MobHazard::new(-10.0, 20.0, 10.0)];

        let step = orchestrator.step(0.0, &pose, false, &hazards, &supervisor, true);
        assert_eq!(step.phase, NavigationPhase::EvadingHazard);
        let cmd = step.steering_command.unwrap();
        // Since mob is on left, character must steer right to avoid!
        assert!(cmd.turn_right_pulse_ms >= 120);
        assert_eq!(cmd.turn_left_pulse_ms, 0);
    }
}
