//! `trajectory_streamer`: Real-time kinematic trajectory streaming, temporal interpolation,
//! and fail-safe mouse actuation dispatcher.
//!
//! Takes a `KinematicPlan` and streams discrete `InputEvent` sequences at host clock intervals,
//! interpolating smooth cursor coordinates, executing click/drag dwell cycles, and gating all
//! output behind `DispatchSupervisor` with guaranteed button-release cleanup on interruption.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.motion.trajectory-stream",
        inputs: &["kinematic-plan", "intent", "supervisor"],
        outputs: &["input-events"],
        subscribes: &[crate::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::dispatch_supervisor::DispatchSupervisor;
use crate::kinematics::{KinematicPlan, Point2D};
use crate::InputEvent;

/// The desired interaction intent when executing a kinematic trajectory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MotionIntent {
    /// Move cursor along path and stop. No mouse clicks.
    Move,
    /// Move cursor along path, then perform click dwell (down -> dwell -> up) at destination.
    Click { button: u8 },
    /// Press button down at start, drag cursor along path, dwell at target, then release.
    Drag { button: u8 },
    /// Move cursor along path and hold position steady for `hover_duration_ms`.
    Hover { hover_duration_ms: u64 },
}

/// Execution phase of the trajectory streamer state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamerPhase {
    NotStarted,
    MovingPath,
    DwellDown,
    Hovering,
    Completed,
    Paused,
    Cancelled,
}

/// Result produced on each tick of the trajectory streamer.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamStep {
    /// Discrete input action events to dispatch on this tick (e.g. MouseMove, MouseDown, MouseUp).
    Events(Vec<InputEvent>),
    /// Trajectory streaming is paused by the dispatch supervisor or safety loss.
    Paused { reason: &'static str },
    /// Trajectory execution successfully completed.
    Completed {
        final_point: Point2D,
        total_elapsed_ms: f64,
    },
    /// Trajectory was cancelled or aborted before completion.
    Cancelled,
}

/// Real-time streaming dispatcher for kinematic trajectories.
#[derive(Debug, Clone, PartialEq)]
pub struct TrajectoryStreamer {
    plan: KinematicPlan,
    intent: MotionIntent,
    phase: StreamerPhase,
    elapsed_path_ms: f64,
    elapsed_dwell_ms: f64,
    last_clock_ms: Option<f64>,
    current_pos: Point2D,
    button_is_down: bool,
    active_button: u8,
    last_waypoint_index: usize,
}

impl TrajectoryStreamer {
    pub fn new(plan: KinematicPlan, intent: MotionIntent) -> Self {
        let initial_pos = plan.start_point().unwrap_or(Point2D::new(0.0, 0.0));
        let active_button = match intent {
            MotionIntent::Click { button } | MotionIntent::Drag { button } => button,
            _ => 0,
        };

        Self {
            plan,
            intent,
            phase: StreamerPhase::NotStarted,
            elapsed_path_ms: 0.0,
            elapsed_dwell_ms: 0.0,
            last_clock_ms: None,
            current_pos: initial_pos,
            button_is_down: false,
            active_button,
            last_waypoint_index: 0,
        }
    }

    pub fn phase(&self) -> StreamerPhase {
        self.phase
    }

    pub fn intent(&self) -> MotionIntent {
        self.intent
    }

    pub fn active_button(&self) -> u8 {
        self.active_button
    }

    pub fn current_pos(&self) -> Point2D {
        self.current_pos
    }

    pub fn is_button_down(&self) -> bool {
        self.button_is_down
    }

    pub fn is_completed(&self) -> bool {
        self.phase == StreamerPhase::Completed
    }

    pub fn is_cancelled(&self) -> bool {
        self.phase == StreamerPhase::Cancelled
    }

    pub fn is_paused(&self) -> bool {
        self.phase == StreamerPhase::Paused
    }

    /// Cancels trajectory execution immediately, emitting an emergency `MouseUp` event if a button was held.
    pub fn cancel(&mut self) -> Vec<InputEvent> {
        let mut events = Vec::new();
        if self.button_is_down {
            events.push(InputEvent::MouseUp {
                button: self.active_button,
            });
            self.button_is_down = false;
        }
        self.phase = StreamerPhase::Cancelled;
        events
    }

    /// Steps the trajectory streamer forward by host clock time `now_ms`.
    /// Gates all motion behind `DispatchSupervisor::may_dispatch`.
    pub fn step(
        &mut self,
        now_ms: f64,
        supervisor: &DispatchSupervisor,
        is_verified: bool,
        recovery_required: bool,
    ) -> StreamStep {
        if self.phase == StreamerPhase::Completed {
            return StreamStep::Completed {
                final_point: self.current_pos,
                total_elapsed_ms: self.elapsed_path_ms + self.elapsed_dwell_ms,
            };
        }
        if self.phase == StreamerPhase::Cancelled {
            return StreamStep::Cancelled;
        }

        // Safety gate check via DispatchSupervisor
        if !supervisor.may_dispatch(is_verified, recovery_required) {
            let mut cleanup_events = Vec::new();
            if self.button_is_down {
                cleanup_events.push(InputEvent::MouseUp {
                    button: self.active_button,
                });
                self.button_is_down = false;
            }
            self.phase = StreamerPhase::Paused;
            self.last_clock_ms = Some(now_ms);

            if !cleanup_events.is_empty() {
                return StreamStep::Events(cleanup_events);
            } else {
                return StreamStep::Paused {
                    reason: "supervisor-halted",
                };
            }
        }

        // Supervisor cleared to dispatch
        if self.phase == StreamerPhase::Paused {
            // Resuming from pause
            self.phase = StreamerPhase::MovingPath;
            self.last_clock_ms = Some(now_ms);
            let mut resume_events = Vec::new();
            if matches!(self.intent, MotionIntent::Drag { .. }) && !self.button_is_down {
                resume_events.push(InputEvent::MouseDown {
                    button: self.active_button,
                });
                self.button_is_down = true;
            }
            if !resume_events.is_empty() {
                return StreamStep::Events(resume_events);
            }
        }

        let delta_ms = match self.last_clock_ms {
            None => 0.0,
            Some(last) => (now_ms - last).max(0.0),
        };
        self.last_clock_ms = Some(now_ms);

        let mut events = Vec::new();

        match self.phase {
            StreamerPhase::NotStarted => {
                self.phase = StreamerPhase::MovingPath;
                if matches!(self.intent, MotionIntent::Drag { .. }) {
                    events.push(InputEvent::MouseDown {
                        button: self.active_button,
                    });
                    self.button_is_down = true;
                }
                let pt = self.sample_position(0.0);
                self.current_pos = pt;
                events.push(InputEvent::MouseMove {
                    x: pt.x.round() as i32,
                    y: pt.y.round() as i32,
                });
                StreamStep::Events(events)
            }
            StreamerPhase::MovingPath => {
                self.elapsed_path_ms += delta_ms;

                if self.elapsed_path_ms < self.plan.total_duration_ms {
                    let pt = self.sample_position(self.elapsed_path_ms);
                    let last_discrete = (
                        self.current_pos.x.round() as i32,
                        self.current_pos.y.round() as i32,
                    );
                    let new_discrete = (pt.x.round() as i32, pt.y.round() as i32);

                    if last_discrete != new_discrete {
                        events.push(InputEvent::MouseMove {
                            x: new_discrete.0,
                            y: new_discrete.1,
                        });
                    }
                    self.current_pos = pt;
                    StreamStep::Events(events)
                } else {
                    // Path motion complete -> reach exact terminal waypoint
                    let target_pos = self.plan.end_point().unwrap_or(self.current_pos);
                    let last_discrete = (
                        self.current_pos.x.round() as i32,
                        self.current_pos.y.round() as i32,
                    );
                    let new_discrete = (target_pos.x.round() as i32, target_pos.y.round() as i32);

                    if last_discrete != new_discrete {
                        events.push(InputEvent::MouseMove {
                            x: new_discrete.0,
                            y: new_discrete.1,
                        });
                    }
                    self.current_pos = target_pos;

                    // Transition to next phase based on intent
                    match self.intent {
                        MotionIntent::Move => {
                            self.phase = StreamerPhase::Completed;
                            if events.is_empty() {
                                StreamStep::Completed {
                                    final_point: self.current_pos,
                                    total_elapsed_ms: self.elapsed_path_ms,
                                }
                            } else {
                                StreamStep::Events(events)
                            }
                        }
                        MotionIntent::Click { button } => {
                            events.push(InputEvent::MouseDown { button });
                            self.button_is_down = true;
                            self.phase = StreamerPhase::DwellDown;
                            self.elapsed_dwell_ms = 0.0;
                            StreamStep::Events(events)
                        }
                        MotionIntent::Drag { .. } => {
                            // Already holding button down during drag; begin release dwell
                            self.phase = StreamerPhase::DwellDown;
                            self.elapsed_dwell_ms = 0.0;
                            if events.is_empty() {
                                StreamStep::Events(vec![])
                            } else {
                                StreamStep::Events(events)
                            }
                        }
                        MotionIntent::Hover { .. } => {
                            self.phase = StreamerPhase::Hovering;
                            self.elapsed_dwell_ms = 0.0;
                            if events.is_empty() {
                                StreamStep::Events(vec![])
                            } else {
                                StreamStep::Events(events)
                            }
                        }
                    }
                }
            }
            StreamerPhase::DwellDown => {
                self.elapsed_dwell_ms += delta_ms;

                if self.elapsed_dwell_ms >= self.plan.dwell_ms {
                    if self.button_is_down {
                        events.push(InputEvent::MouseUp {
                            button: self.active_button,
                        });
                        self.button_is_down = false;
                    }
                    self.phase = StreamerPhase::Completed;
                    StreamStep::Events(events)
                } else {
                    StreamStep::Events(events)
                }
            }
            StreamerPhase::Hovering => {
                self.elapsed_dwell_ms += delta_ms;
                let target_hover = match self.intent {
                    MotionIntent::Hover { hover_duration_ms } => hover_duration_ms as f64,
                    _ => 0.0,
                };

                if self.elapsed_dwell_ms >= target_hover {
                    self.phase = StreamerPhase::Completed;
                    StreamStep::Completed {
                        final_point: self.current_pos,
                        total_elapsed_ms: self.elapsed_path_ms + self.elapsed_dwell_ms,
                    }
                } else {
                    StreamStep::Events(events)
                }
            }
            StreamerPhase::Completed => StreamStep::Completed {
                final_point: self.current_pos,
                total_elapsed_ms: self.elapsed_path_ms + self.elapsed_dwell_ms,
            },
            StreamerPhase::Cancelled => StreamStep::Cancelled,
            StreamerPhase::Paused => StreamStep::Paused { reason: "paused" },
        }
    }

    /// Piecewise linear interpolation between trajectory waypoints based on elapsed time.
    fn sample_position(&mut self, elapsed_ms: f64) -> Point2D {
        if self.plan.points.is_empty() {
            return self.current_pos;
        }
        if self.plan.points.len() == 1 || elapsed_ms <= 0.0 {
            return self.plan.points[0].to_point2d();
        }
        if elapsed_ms >= self.plan.total_duration_ms {
            return self.plan.points[self.plan.points.len() - 1].to_point2d();
        }

        // Advance search index monotonically from last cached waypoint
        let n = self.plan.points.len();
        let mut idx = self.last_waypoint_index;

        while idx + 1 < n && self.plan.points[idx + 1].elapsed_ms < elapsed_ms {
            idx += 1;
        }
        self.last_waypoint_index = idx;

        if idx + 1 >= n {
            return self.plan.points[n - 1].to_point2d();
        }

        let p0 = &self.plan.points[idx];
        let p1 = &self.plan.points[idx + 1];
        let dt = p1.elapsed_ms - p0.elapsed_ms;

        let alpha = if dt > 1e-6 {
            ((elapsed_ms - p0.elapsed_ms) / dt).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let x = p0.x + alpha * (p1.x - p0.x);
        let y = p0.y + alpha * (p1.y - p0.y);
        Point2D::new(x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_supervisor::OperatingMode;
    use crate::kinematics::TimedPoint;

    fn make_test_plan(duration_ms: f64, dwell_ms: f64) -> KinematicPlan {
        let points = vec![
            TimedPoint::new(100.0, 100.0, 0.0),
            TimedPoint::new(200.0, 150.0, duration_ms * 0.5),
            TimedPoint::new(300.0, 200.0, duration_ms),
        ];
        KinematicPlan::new(points, duration_ms, dwell_ms)
    }

    #[test]
    fn test_streamer_move_only_smooth_interpolation() {
        let plan = make_test_plan(100.0, 50.0);
        let mut streamer = TrajectoryStreamer::new(plan, MotionIntent::Move);

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Tick 0ms (Start)
        let step0 = streamer.step(0.0, &supervisor, true, false);
        if let StreamStep::Events(events) = step0 {
            assert_eq!(events.len(), 1);
            assert_eq!(events[0], InputEvent::MouseMove { x: 100, y: 100 });
        } else {
            panic!("Expected Events at step 0");
        }

        // Tick 50ms (Midpoint)
        let step50 = streamer.step(50.0, &supervisor, true, false);
        if let StreamStep::Events(events) = step50 {
            assert!(!events.is_empty());
            assert_eq!(events[0], InputEvent::MouseMove { x: 200, y: 150 });
        } else {
            panic!("Expected Events at step 50");
        }

        // Tick 100ms (Finish path)
        let step100 = streamer.step(100.0, &supervisor, true, false);
        match step100 {
            StreamStep::Events(events) => {
                assert_eq!(events[0], InputEvent::MouseMove { x: 300, y: 200 });
            }
            StreamStep::Completed { final_point, .. } => {
                assert_eq!(final_point, Point2D::new(300.0, 200.0));
            }
            _ => panic!("Expected Events or Completed at step 100"),
        }

        // Tick 110ms (Done)
        let step110 = streamer.step(110.0, &supervisor, true, false);
        if let StreamStep::Completed { final_point, .. } = step110 {
            assert_eq!(final_point, Point2D::new(300.0, 200.0));
        } else {
            panic!("Expected Completed at step 110");
        }
        assert!(streamer.is_completed());
    }

    #[test]
    fn test_streamer_click_intent_flow() {
        let plan = make_test_plan(100.0, 40.0);
        let mut streamer = TrajectoryStreamer::new(plan, MotionIntent::Click { button: 1 });

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Start and move
        streamer.step(0.0, &supervisor, true, false);
        streamer.step(50.0, &supervisor, true, false);

        // Reach destination at 100ms -> MouseDown emitted
        let step100 = streamer.step(100.0, &supervisor, true, false);
        if let StreamStep::Events(events) = step100 {
            assert!(events.contains(&InputEvent::MouseDown { button: 1 }));
            assert!(streamer.is_button_down());
            assert_eq!(streamer.phase(), StreamerPhase::DwellDown);
        } else {
            panic!("Expected MouseDown event at path finish");
        }

        // At 120ms (during dwell) -> button still down
        let step120 = streamer.step(120.0, &supervisor, true, false);
        if let StreamStep::Events(events) = step120 {
            assert!(events.is_empty());
            assert!(streamer.is_button_down());
        }

        // At 140ms (dwell complete) -> MouseUp emitted
        let step140 = streamer.step(140.0, &supervisor, true, false);
        if let StreamStep::Events(events) = step140 {
            assert!(events.contains(&InputEvent::MouseUp { button: 1 }));
            assert!(!streamer.is_button_down());
            assert!(streamer.is_completed());
        } else {
            panic!("Expected MouseUp event on dwell completion");
        }
    }

    #[test]
    fn test_streamer_drag_intent_flow() {
        let plan = make_test_plan(100.0, 50.0);
        let mut streamer = TrajectoryStreamer::new(plan, MotionIntent::Drag { button: 1 });

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Step 0 -> MouseDown emitted immediately at start point!
        let step0 = streamer.step(0.0, &supervisor, true, false);
        if let StreamStep::Events(events) = step0 {
            assert!(events.contains(&InputEvent::MouseDown { button: 1 }));
            assert!(streamer.is_button_down());
        } else {
            panic!("Expected MouseDown on drag start");
        }

        // Move to 50ms while dragging
        streamer.step(50.0, &supervisor, true, false);
        assert!(streamer.is_button_down());

        // Reach path end at 100ms
        streamer.step(100.0, &supervisor, true, false);
        assert!(streamer.is_button_down());
        assert_eq!(streamer.phase(), StreamerPhase::DwellDown);

        // Dwell finishes at 150ms -> MouseUp emitted
        let step150 = streamer.step(150.0, &supervisor, true, false);
        if let StreamStep::Events(events) = step150 {
            assert!(events.contains(&InputEvent::MouseUp { button: 1 }));
            assert!(!streamer.is_button_down());
            assert!(streamer.is_completed());
        } else {
            panic!("Expected MouseUp at drag finish");
        }
    }

    #[test]
    fn test_streamer_dispatch_supervisor_pause_and_resume() {
        let plan = make_test_plan(100.0, 50.0);
        let mut streamer = TrajectoryStreamer::new(plan, MotionIntent::Drag { button: 1 });

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Start drag at t = 0
        streamer.step(0.0, &supervisor, true, false);
        assert!(streamer.is_button_down());

        // At t = 30, user takes over (implicit pause triggered on supervisor)
        supervisor.implicit_pause(
            crate::dispatch_supervisor::PauseTrigger::MouseActivity,
            30.0,
        );

        // Stepping streamer while supervisor halts emits emergency MouseUp release!
        let halt_step = streamer.step(30.0, &supervisor, true, false);
        if let StreamStep::Events(events) = halt_step {
            assert!(events.contains(&InputEvent::MouseUp { button: 1 }));
            assert!(
                !streamer.is_button_down(),
                "Button must be released on pause"
            );
            assert!(streamer.is_paused());
        } else {
            panic!("Expected release event on supervisor pause");
        }

        // Further steps while paused return Paused
        let paused_step = streamer.step(40.0, &supervisor, true, false);
        assert!(matches!(paused_step, StreamStep::Paused { .. }));

        // Complete Normal-mode quiet window (3000ms) + pre-resume countdown (3000ms)
        supervisor.observe(3030.0, true, false);
        supervisor.observe(6030.0, true, false);
        assert!(supervisor.may_dispatch(true, false));

        // Stepping streamer resumes drag, re-pressing MouseDown to continue path
        let resume_step = streamer.step(6030.0, &supervisor, true, false);
        if let StreamStep::Events(events) = resume_step {
            assert!(events.contains(&InputEvent::MouseDown { button: 1 }));
            assert!(streamer.is_button_down());
        } else {
            panic!("Expected MouseDown re-press on drag resume");
        }
    }

    #[test]
    fn test_streamer_cancel_cleans_up_held_buttons() {
        let plan = make_test_plan(100.0, 50.0);
        let mut streamer = TrajectoryStreamer::new(plan, MotionIntent::Drag { button: 1 });

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        streamer.step(0.0, &supervisor, true, false);
        assert!(streamer.is_button_down());

        // Cancel mid-stream
        let cleanup = streamer.cancel();
        assert_eq!(cleanup.len(), 1);
        assert_eq!(cleanup[0], InputEvent::MouseUp { button: 1 });
        assert!(!streamer.is_button_down());
        assert!(streamer.is_cancelled());
    }
}
