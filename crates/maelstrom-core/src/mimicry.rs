//! `mimicry`: Game-agnostic player demonstration recorder, timing/placement-preserving
//! replayer, and automatic `PrimitiveCommand` decomposer.
//!
//! Any game pack or platform runner can record synchronized `(InputEvent, ObservationSnapshot)`
//! traces and decompose them into reusable `PrimitiveCommand`s without game-specific coupling.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::primitives::{InteractFilter, PathTarget, PrimitiveCommand};
use crate::steering::Pose2D;
use crate::InputEvent;

/// Game-agnostic observation snapshot captured alongside an input event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ObservationSnapshot {
    pub timestamp_ms: f64,
    pub pose: Option<Pose2D>,
    pub prompt_text: Option<String>,
    pub in_combat: bool,
    pub is_loading: bool,
    pub health_ratio: Option<f64>,
    pub mana_ratio: Option<f64>,
    pub zone: String,
}

/// Single synchronized sample in a game-agnostic demonstration trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenericDemoSample {
    pub timestamp_ms: f64,
    pub event: InputEvent,
    pub observation: ObservationSnapshot,
}

/// Complete recorded player demonstration across input and observation streams.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GenericDemonstrationTrace {
    pub session_name: String,
    pub samples: Vec<GenericDemoSample>,
}

impl GenericDemonstrationTrace {
    pub fn new(session_name: &str) -> Self {
        Self {
            session_name: session_name.to_string(),
            samples: Vec::new(),
        }
    }

    pub fn record(&mut self, timestamp_ms: f64, event: InputEvent, observation: ObservationSnapshot) {
        self.samples.push(GenericDemoSample {
            timestamp_ms,
            event,
            observation,
        });
    }

    /// Replays the recorded inputs with exact relative timing (`delta_ms`) from `start_ms`.
    pub fn replay_schedule(&self, start_ms: f64) -> Vec<(f64, InputEvent)> {
        let Some(first) = self.samples.first() else {
            return Vec::new();
        };
        let t0 = first.timestamp_ms;
        self.samples
            .iter()
            .map(|s| (start_ms + (s.timestamp_ms - t0).max(0.0), s.event.clone()))
            .collect()
    }
}

/// Decomposes a raw `GenericDemonstrationTrace` into actionable `PrimitiveCommand`s.
pub struct GenericAutoCardSynthesizer;

impl GenericAutoCardSynthesizer {
    /// Segments a demonstration trace into high-level `PrimitiveCommand`s:
    /// - Movement segments (`VK_W` / `0x57` held) -> `SoftPath(PathTarget::Coord)` at end pose
    /// - Interact pulses (`VK_X` / `0x58`) -> `Interact(InteractFilter::Contains(...))`
    pub fn decompose_to_primitives(trace: &GenericDemonstrationTrace) -> Vec<PrimitiveCommand> {
        let mut commands = Vec::new();
        let mut moving = false;

        for sample in &trace.samples {
            match &sample.event {
                InputEvent::KeyDown { key_code: 0x57 } => {
                    moving = true;
                }
                InputEvent::KeyUp { key_code: 0x57 } if moving => {
                    moving = false;
                    if let Some(p) = sample.observation.pose {
                        commands.push(PrimitiveCommand::SoftPath(PathTarget::Coord {
                            x: p.x,
                            y: p.y,
                            tolerance: 2.5,
                        }));
                    }
                }
                InputEvent::KeyDown { key_code: 0x58 } => {
                    let filter = sample
                        .observation
                        .prompt_text
                        .as_ref()
                        .map(|s| InteractFilter::Contains(s.clone()))
                        .unwrap_or(InteractFilter::AnyPrompt);
                    commands.push(PrimitiveCommand::Interact(filter));
                }
                _ => {}
            }
        }

        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generic_trace_replay_and_decomposition() {
        let mut trace = GenericDemonstrationTrace::new("GenericRun");
        let obs_walk = ObservationSnapshot {
            timestamp_ms: 100.0,
            pose: Some(Pose2D {
                x: 0.0,
                y: 0.0,
                yaw_rad: 0.0,
            }),
            zone: "Hub".into(),
            ..Default::default()
        };
        let obs_end = ObservationSnapshot {
            timestamp_ms: 600.0,
            pose: Some(Pose2D {
                x: 12.0,
                y: 4.0,
                yaw_rad: 0.0,
            }),
            prompt_text: Some("Open Chest".into()),
            zone: "Hub".into(),
            ..Default::default()
        };

        trace.record(100.0, InputEvent::KeyDown { key_code: 0x57 }, obs_walk);
        trace.record(600.0, InputEvent::KeyUp { key_code: 0x57 }, obs_end.clone());
        trace.record(700.0, InputEvent::KeyDown { key_code: 0x58 }, obs_end);

        let sched = trace.replay_schedule(2000.0);
        assert_eq!(sched.len(), 3);
        assert_eq!(sched[0].0, 2000.0);
        assert_eq!(sched[2].0, 2600.0);

        let prims = GenericAutoCardSynthesizer::decompose_to_primitives(&trace);
        assert_eq!(prims.len(), 2);
        assert!(matches!(
            prims[0],
            PrimitiveCommand::SoftPath(PathTarget::Coord { x, y, .. }) if x == 12.0 && y == 4.0
        ));
        assert!(matches!(
            prims[1],
            PrimitiveCommand::Interact(InteractFilter::Contains(_))
        ));
    }
}
