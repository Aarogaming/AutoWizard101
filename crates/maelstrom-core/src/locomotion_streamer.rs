//! `locomotion_streamer`: Real-time keyboard pulse streamer and locomotion actuator.
//!
//! Translates high-level steering commands (`SteeringCommand` from pure pursuit or costmap
//! kinematic planners) and held-key pulses (`W`, `A`, `S`, `D`) into safe, continuous
//! `KeyDown` and `KeyUp` input sequences gated by `DispatchSupervisor`.
//!
//! Enforces critical runtime safety invariants:
//! 1. Fail-safe release: Every pressed key is immediately released (`KeyUp`) if
//!    `DispatchSupervisor` pauses or revokes dispatch authority (e.g. loading screen,
//!    focus loss, or mouse activity).
//! 2. Zero runaway: Held keys cannot get stuck down across clock ticks, restarts,
//!    or user takeover interventions.
//! 3. Single input ownership: Complies with affine capability token semantics.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.input.locomotion-pulses",
        inputs: &["steering-commands"],
        outputs: &["key-pulses"],
        subscribes: &[crate::data_service::DataTopic::Actions],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::dispatch_supervisor::DispatchSupervisor;
use crate::steering::SteeringCommand;
use crate::InputEvent;

/// Canonical locomotion keys used for character navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LocomotionKey {
    /// Move forward: 'W' (Virtual Key 0x57).
    Forward,
    /// Turn/strafe left: 'A' (Virtual Key 0x41).
    TurnLeft,
    /// Turn/strafe right: 'D' (Virtual Key 0x44).
    TurnRight,
    /// Move backward: 'S' (Virtual Key 0x53).
    Reverse,
    /// Custom key code (e.g. jump 'Space' 0x20, interact 'X' 0x58).
    Custom(u32),
}

impl LocomotionKey {
    /// Returns the standard Windows virtual key code.
    pub const fn virtual_key_code(&self) -> u32 {
        match self {
            Self::Forward => 0x57,
            Self::TurnLeft => 0x41,
            Self::TurnRight => 0x44,
            Self::Reverse => 0x53,
            Self::Custom(code) => *code,
        }
    }
}

/// Operational phase of the locomotion streamer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocomotionPhase {
    /// No movement pulses queued; character is stationary.
    Idle,
    /// Actively streaming keyboard pulses.
    Pulsing,
    /// Temporarily paused by the dispatch supervisor (keys safely released).
    Paused,
    /// All queued pulses have completed execution.
    Completed,
    /// Movement was cancelled or aborted.
    Cancelled,
}

/// Result produced on each tick of the locomotion streamer.
#[derive(Debug, Clone, PartialEq)]
pub enum LocomotionStep {
    /// Input action events (KeyDown / KeyUp) to dispatch on this tick.
    Events(Vec<InputEvent>),
    /// Streamer is idle with no active pulses.
    Idle,
    /// Movement is paused by the supervisor or unverified observations.
    Paused { reason: &'static str },
    /// Locomotion pulse sequence successfully completed.
    Completed { total_duration_ms: f64 },
    /// Locomotion was cancelled.
    Cancelled,
}

/// Internal tracking record for a single key pulse.
#[derive(Debug, Clone, PartialEq)]
struct ActivePulse {
    key: LocomotionKey,
    duration_ms: f64,
    elapsed_ms: f64,
    is_down: bool,
}

/// Real-time streaming dispatcher for keyboard-based locomotion.
#[derive(Debug, Clone, PartialEq)]
pub struct LocomotionStreamer {
    pulses: Vec<ActivePulse>,
    phase: LocomotionPhase,
    last_clock_ms: Option<f64>,
    total_elapsed_ms: f64,
}

impl Default for LocomotionStreamer {
    fn default() -> Self {
        Self::new()
    }
}

impl LocomotionStreamer {
    /// Creates a new idle `LocomotionStreamer`.
    pub fn new() -> Self {
        Self {
            pulses: Vec::new(),
            phase: LocomotionPhase::Idle,
            last_clock_ms: None,
            total_elapsed_ms: 0.0,
        }
    }

    /// Loads an actionable `SteeringCommand` (forward, turn left/right, reverse pulses).
    pub fn load_steering_command(&mut self, cmd: &SteeringCommand) -> Result<(), &'static str> {
        if cmd.is_arrived {
            self.cancel();
            self.phase = LocomotionPhase::Completed;
            return Ok(());
        }

        self.pulses.clear();
        self.total_elapsed_ms = 0.0;
        self.last_clock_ms = None;

        if cmd.forward_pulse_ms > 0 {
            self.pulses.push(ActivePulse {
                key: LocomotionKey::Forward,
                duration_ms: cmd.forward_pulse_ms as f64,
                elapsed_ms: 0.0,
                is_down: false,
            });
        }

        if cmd.turn_left_pulse_ms > 0 {
            self.pulses.push(ActivePulse {
                key: LocomotionKey::TurnLeft,
                duration_ms: cmd.turn_left_pulse_ms as f64,
                elapsed_ms: 0.0,
                is_down: false,
            });
        }

        if cmd.turn_right_pulse_ms > 0 {
            self.pulses.push(ActivePulse {
                key: LocomotionKey::TurnRight,
                duration_ms: cmd.turn_right_pulse_ms as f64,
                elapsed_ms: 0.0,
                is_down: false,
            });
        }

        if cmd.reverse_pulse_ms > 0 {
            self.pulses.push(ActivePulse {
                key: LocomotionKey::Reverse,
                duration_ms: cmd.reverse_pulse_ms as f64,
                elapsed_ms: 0.0,
                is_down: false,
            });
        }

        if self.pulses.is_empty() {
            self.phase = LocomotionPhase::Idle;
        } else {
            self.phase = LocomotionPhase::Pulsing;
        }

        Ok(())
    }

    /// Queues an arbitrary single key pulse (e.g. forward `W` for 300ms).
    pub fn queue_key_pulse(&mut self, key: LocomotionKey, duration_ms: u32) {
        if duration_ms == 0 {
            return;
        }

        self.pulses.push(ActivePulse {
            key,
            duration_ms: duration_ms as f64,
            elapsed_ms: 0.0,
            is_down: false,
        });

        if self.phase != LocomotionPhase::Paused {
            self.phase = LocomotionPhase::Pulsing;
        }
    }

    /// Advances the locomotion streamer by clock time `now_ms`.
    ///
    /// Gates all keystroke actuation behind `DispatchSupervisor::may_dispatch`.
    /// If authority is withheld, safely releases all held keys immediately.
    pub fn step(
        &mut self,
        now_ms: f64,
        supervisor: &DispatchSupervisor,
        is_verified: bool,
        recovery_required: bool,
    ) -> LocomotionStep {
        // 1. Safety check via DispatchSupervisor
        if !supervisor.may_dispatch(is_verified, recovery_required) {
            let mut cleanup_events = Vec::new();

            // Emergency fail-safe: release any keys that are currently down
            for pulse in &mut self.pulses {
                if pulse.is_down {
                    cleanup_events.push(InputEvent::KeyUp {
                        key_code: pulse.key.virtual_key_code(),
                    });
                    pulse.is_down = false;
                }
            }

            self.phase = LocomotionPhase::Paused;
            self.last_clock_ms = Some(now_ms);

            if !cleanup_events.is_empty() {
                return LocomotionStep::Events(cleanup_events);
            }
            return LocomotionStep::Paused {
                reason: "supervisor-safety-gate",
            };
        }

        // 2. Unpause transition if dispatch authority is restored
        if self.phase == LocomotionPhase::Paused {
            if self.pulses.is_empty() {
                self.phase = LocomotionPhase::Completed;
            } else {
                self.phase = LocomotionPhase::Pulsing;
            }
        }

        if self.phase == LocomotionPhase::Idle {
            return LocomotionStep::Idle;
        }

        if self.phase == LocomotionPhase::Completed {
            return LocomotionStep::Completed {
                total_duration_ms: self.total_elapsed_ms,
            };
        }

        if self.phase == LocomotionPhase::Cancelled {
            return LocomotionStep::Cancelled;
        }

        // 3. Clock delta evaluation
        let dt = if let Some(last) = self.last_clock_ms {
            (now_ms - last).max(0.0)
        } else {
            0.0
        };
        self.last_clock_ms = Some(now_ms);
        self.total_elapsed_ms += dt;

        // 4. Pulse stepping & event collection
        let mut events = Vec::new();

        for pulse in &mut self.pulses {
            // Initiate key press on first active step
            if !pulse.is_down && pulse.elapsed_ms < pulse.duration_ms {
                events.push(InputEvent::KeyDown {
                    key_code: pulse.key.virtual_key_code(),
                });
                pulse.is_down = true;
            }

            pulse.elapsed_ms += dt;

            // Release key when duration elapses
            if pulse.is_down && pulse.elapsed_ms >= pulse.duration_ms {
                events.push(InputEvent::KeyUp {
                    key_code: pulse.key.virtual_key_code(),
                });
                pulse.is_down = false;
            }
        }

        // Retain only pulses that have not yet expired
        self.pulses
            .retain(|p| p.elapsed_ms < p.duration_ms || p.is_down);

        if self.pulses.is_empty() {
            self.phase = LocomotionPhase::Completed;
            if !events.is_empty() {
                return LocomotionStep::Events(events);
            }
            return LocomotionStep::Completed {
                total_duration_ms: self.total_elapsed_ms,
            };
        }

        LocomotionStep::Events(events)
    }

    /// Cancels locomotion immediately, releasing all held keys.
    pub fn cancel(&mut self) -> Vec<InputEvent> {
        let mut events = Vec::new();
        for pulse in &mut self.pulses {
            if pulse.is_down {
                events.push(InputEvent::KeyUp {
                    key_code: pulse.key.virtual_key_code(),
                });
                pulse.is_down = false;
            }
        }
        self.pulses.clear();
        self.phase = LocomotionPhase::Cancelled;
        events
    }

    /// Emits unconditional emergency `KeyUp` events for standard locomotion keys (W, A, S, D).
    pub fn emergency_release_all(&mut self) -> Vec<InputEvent> {
        let mut events = self.cancel();
        for key in [
            LocomotionKey::Forward,
            LocomotionKey::TurnLeft,
            LocomotionKey::TurnRight,
            LocomotionKey::Reverse,
        ] {
            let code = key.virtual_key_code();
            if !events
                .iter()
                .any(|e| matches!(e, InputEvent::KeyUp { key_code } if *key_code == code))
            {
                events.push(InputEvent::KeyUp { key_code: code });
            }
        }
        events
    }

    /// Returns whether any key is currently pressed down.
    #[inline]
    pub fn is_any_key_down(&self) -> bool {
        self.pulses.iter().any(|p| p.is_down)
    }

    /// Returns a list of all keys currently in the pressed down state.
    pub fn held_keys(&self) -> Vec<LocomotionKey> {
        self.pulses
            .iter()
            .filter(|p| p.is_down)
            .map(|p| p.key)
            .collect()
    }

    #[inline]
    pub fn phase(&self) -> LocomotionPhase {
        self.phase
    }

    #[inline]
    pub fn active_pulse_count(&self) -> usize {
        self.pulses.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_supervisor::OperatingMode;

    fn setup_test_supervisor() -> DispatchSupervisor {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor
    }

    #[test]
    fn test_locomotion_initialization_and_idle() {
        let streamer = LocomotionStreamer::new();
        assert_eq!(streamer.phase(), LocomotionPhase::Idle);
        assert!(!streamer.is_any_key_down());
        assert_eq!(streamer.active_pulse_count(), 0);
    }

    #[test]
    fn test_load_steering_command_and_step_execution() {
        let supervisor = setup_test_supervisor();
        let mut streamer = LocomotionStreamer::new();

        let mut cmd = SteeringCommand::idle();
        cmd.forward_pulse_ms = 200; // 'W' for 200ms
        cmd.turn_left_pulse_ms = 50; // 'A' for 50ms

        streamer.load_steering_command(&cmd).unwrap();
        assert_eq!(streamer.phase(), LocomotionPhase::Pulsing);
        assert_eq!(streamer.active_pulse_count(), 2);

        // Step 1 at t=0ms: both keys should receive KeyDown
        let step1 = streamer.step(0.0, &supervisor, true, false);
        if let LocomotionStep::Events(events) = step1 {
            assert!(events.contains(&InputEvent::KeyDown { key_code: 0x57 })); // W
            assert!(events.contains(&InputEvent::KeyDown { key_code: 0x41 })); // A
            assert!(streamer.is_any_key_down());
        } else {
            panic!("Expected KeyDown events on step 1");
        }

        // Step 2 at t=60ms: 'A' pulse (50ms) expired -> should emit KeyUp for A (0x41)
        let step2 = streamer.step(60.0, &supervisor, true, false);
        if let LocomotionStep::Events(events) = step2 {
            assert!(events.contains(&InputEvent::KeyUp { key_code: 0x41 })); // A released
            assert!(!events.contains(&InputEvent::KeyUp { key_code: 0x57 })); // W still down
            assert!(streamer.held_keys().contains(&LocomotionKey::Forward));
        } else {
            panic!("Expected KeyUp for A on step 2");
        }

        // Step 3 at t=210ms: 'W' pulse (200ms) expired -> should emit KeyUp for W (0x57)
        let step3 = streamer.step(210.0, &supervisor, true, false);
        if let LocomotionStep::Events(events) = step3 {
            assert!(events.contains(&InputEvent::KeyUp { key_code: 0x57 })); // W released
            assert!(!streamer.is_any_key_down());
        } else {
            panic!("Expected KeyUp for W on step 3");
        }

        // Step 4: Streamer has completed
        let step4 = streamer.step(220.0, &supervisor, true, false);
        assert_eq!(
            step4,
            LocomotionStep::Completed {
                total_duration_ms: 210.0
            }
        );
        assert_eq!(streamer.phase(), LocomotionPhase::Completed);
    }

    #[test]
    fn test_fail_safe_release_when_supervisor_pauses() {
        let mut supervisor = setup_test_supervisor();
        let mut streamer = LocomotionStreamer::new();

        streamer.queue_key_pulse(LocomotionKey::Forward, 500);

        // Initiate forward pulse
        let _ = streamer.step(0.0, &supervisor, true, false);
        assert!(streamer.is_any_key_down());

        // Supervisor implicitly pauses (e.g. loading screen or user mouse movement)
        supervisor.implicit_pause(crate::dispatch_supervisor::PauseTrigger::Loading, 50.0);
        assert!(!supervisor.may_dispatch(true, false));

        // Stepping during pause MUST immediately emit KeyUp to release stuck keys!
        let step_paused = streamer.step(50.0, &supervisor, true, false);
        if let LocomotionStep::Events(events) = step_paused {
            assert!(events.contains(&InputEvent::KeyUp { key_code: 0x57 }));
            assert!(!streamer.is_any_key_down());
            assert_eq!(streamer.phase(), LocomotionPhase::Paused);
        } else {
            panic!("Expected emergency KeyUp release when paused");
        }
    }

    #[test]
    fn test_cancel_and_emergency_release_all() {
        let supervisor = setup_test_supervisor();
        let mut streamer = LocomotionStreamer::new();

        streamer.queue_key_pulse(LocomotionKey::TurnRight, 200);
        let _ = streamer.step(0.0, &supervisor, true, false);
        assert!(streamer.is_any_key_down());

        // Cancel emits KeyUp for the active key
        let cancel_events = streamer.cancel();
        assert_eq!(cancel_events, vec![InputEvent::KeyUp { key_code: 0x44 }]);
        assert_eq!(streamer.phase(), LocomotionPhase::Cancelled);
        assert!(!streamer.is_any_key_down());

        // Emergency release ensures all 4 keys are released
        let emergency_events = streamer.emergency_release_all();
        assert_eq!(emergency_events.len(), 4);
    }
}
