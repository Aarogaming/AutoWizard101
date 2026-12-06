//! `mimicry`: Game-agnostic player demonstration recorder, timing/placement-preserving
//! replayer, binding-aware `PrimitiveCommand` decomposer, empirical binding discovery,
//! and versioned last-known-good binding rollback registry.
//!
//! Any game pack or platform runner can record synchronized `(InputEvent, ObservationSnapshot)`
//! traces and decompose them into reusable `PrimitiveCommand`s without hardcoded keymaps or
//! coordinate requirements.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.learning.demonstration-mimicry",
        inputs: &["demonstration-traces"],
        outputs: &["replay-plans", "binding-candidates"],
        subscribes: &[crate::data_service::DataTopic::Knowledge, crate::data_service::DataTopic::Intent],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::primitives::{InteractFilter, PathTarget, PrimitiveCommand};
use crate::steering::Pose2D;
use crate::InputEvent;

/// Abstract input trigger bound by a game adapter's control profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BindingTrigger {
    Key(u32),
    MouseButton(u8),
}

/// Adapter-declared control bindings mapping semantic actions to concrete OS triggers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlBindingProfile {
    pub profile_id: String,
    pub move_forward: BindingTrigger,
    pub interact: BindingTrigger,
}

impl Default for ControlBindingProfile {
    fn default() -> Self {
        Self {
            profile_id: "default-wasd-x".to_string(),
            move_forward: BindingTrigger::Key(0x57), // VK_W
            interact: BindingTrigger::Key(0x58),     // VK_X
        }
    }
}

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

    pub fn record(
        &mut self,
        timestamp_ms: f64,
        event: InputEvent,
        observation: ObservationSnapshot,
    ) {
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
    /// Backward-compatible decomposition using the default `W`/`X` profile.
    pub fn decompose_to_primitives(trace: &GenericDemonstrationTrace) -> Vec<PrimitiveCommand> {
        Self::decompose_with_profile(trace, &ControlBindingProfile::default())
    }

    /// Binding-aware decomposition supporting remapped keys, mouse interaction, and both
    /// coordinate-based and vision-only (prompt/zone) arrival evidence.
    pub fn decompose_with_profile(
        trace: &GenericDemonstrationTrace,
        profile: &ControlBindingProfile,
    ) -> Vec<PrimitiveCommand> {
        let mut commands = Vec::new();
        let mut moving = false;
        let mut move_start_pose: Option<Pose2D> = None;
        let mut move_start_zone = String::new();

        for sample in &trace.samples {
            if matches_start_trigger(&sample.event, profile.move_forward) {
                moving = true;
                move_start_pose = sample.observation.pose;
                move_start_zone = sample.observation.zone.clone();
                continue;
            }

            if moving && matches_end_trigger(&sample.event, profile.move_forward) {
                moving = false;
                if let Some(p) = sample.observation.pose {
                    commands.push(PrimitiveCommand::SoftPath(PathTarget::Coord {
                        x: p.x,
                        y: p.y,
                        tolerance: 2.5,
                    }));
                } else if let Some(ref prompt) = sample.observation.prompt_text {
                    if !prompt.trim().is_empty() {
                        commands.push(PrimitiveCommand::SoftPath(PathTarget::NearestEntity(
                            prompt.clone(),
                        )));
                    }
                } else if !sample.observation.zone.is_empty()
                    && sample.observation.zone != move_start_zone
                {
                    commands.push(PrimitiveCommand::SoftPath(PathTarget::Zone(
                        sample.observation.zone.clone(),
                    )));
                } else if move_start_pose.is_none() {
                    commands.push(PrimitiveCommand::SoftPath(PathTarget::NearestEntity(
                        "visual-arrival".to_string(),
                    )));
                }
                continue;
            }

            if matches_interact_trigger(&sample.event, profile.interact) {
                let filter = sample
                    .observation
                    .prompt_text
                    .as_ref()
                    .map(|s| InteractFilter::Contains(s.clone()))
                    .unwrap_or(InteractFilter::AnyPrompt);
                commands.push(PrimitiveCommand::Interact(filter));
            }
        }

        commands
    }
}

fn matches_start_trigger(event: &InputEvent, trigger: BindingTrigger) -> bool {
    match (event, trigger) {
        (InputEvent::KeyDown { key_code }, BindingTrigger::Key(k)) => *key_code == k,
        (InputEvent::MouseDown { button }, BindingTrigger::MouseButton(b)) => *button == b,
        _ => false,
    }
}

fn matches_end_trigger(event: &InputEvent, trigger: BindingTrigger) -> bool {
    match (event, trigger) {
        (InputEvent::KeyUp { key_code }, BindingTrigger::Key(k)) => *key_code == k,
        (InputEvent::MouseUp { button }, BindingTrigger::MouseButton(b)) => *button == b,
        _ => false,
    }
}

fn matches_interact_trigger(event: &InputEvent, trigger: BindingTrigger) -> bool {
    match (event, trigger) {
        (InputEvent::KeyDown { key_code }, BindingTrigger::Key(k))
        | (InputEvent::KeyPress { key_code }, BindingTrigger::Key(k)) => *key_code == k,
        (InputEvent::MouseDown { button }, BindingTrigger::MouseButton(b))
        | (InputEvent::MouseClick { button, .. }, BindingTrigger::MouseButton(b)) => *button == b,
        _ => false,
    }
}

/// Candidate control binding discovered empirically from a demonstration trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredBindingCandidate {
    pub semantic_action: String,
    pub trigger: BindingTrigger,
    pub evidence_note: String,
}

/// Discovers candidate control bindings (`MoveForward`, `Interact`) from an unconfigured
/// demonstration trace by correlating held keys with pose/visual arrival and clicks/pulses
/// with prompt transitions.
pub struct BindingDiscoveryEngine;

impl BindingDiscoveryEngine {
    pub fn discover_candidates(
        trace: &GenericDemonstrationTrace,
    ) -> Vec<DiscoveredBindingCandidate> {
        let mut discovered = Vec::new();
        let mut active_key: Option<(u32, usize)> = None;

        for (idx, sample) in trace.samples.iter().enumerate() {
            match sample.event {
                InputEvent::KeyDown { key_code } => {
                    if active_key.is_none() {
                        active_key = Some((key_code, idx));
                    }
                }
                InputEvent::KeyUp { key_code } => {
                    if let Some((down_key, start_idx)) = active_key {
                        if down_key == key_code {
                            active_key = None;
                            let start_obs = &trace.samples[start_idx].observation;
                            let end_obs = &sample.observation;
                            let pose_moved = match (start_obs.pose, end_obs.pose) {
                                (Some(a), Some(b)) => {
                                    let dx = b.x - a.x;
                                    let dy = b.y - a.y;
                                    (dx * dx + dy * dy) > 1.0
                                }
                                _ => false,
                            };
                            let visual_arrived =
                                start_obs.prompt_text.is_none() && end_obs.prompt_text.is_some();
                            if pose_moved || visual_arrived {
                                discovered.push(DiscoveredBindingCandidate {
                                    semantic_action: "MoveForward".to_string(),
                                    trigger: BindingTrigger::Key(key_code),
                                    evidence_note: if pose_moved {
                                        "pose-delta-after-hold".to_string()
                                    } else {
                                        "visual-prompt-appeared-after-hold".to_string()
                                    },
                                });
                            }
                        }
                    }
                }
                InputEvent::MouseClick { button, .. } | InputEvent::MouseDown { button } => {
                    if sample.observation.prompt_text.is_some() {
                        discovered.push(DiscoveredBindingCandidate {
                            semantic_action: "Interact".to_string(),
                            trigger: BindingTrigger::MouseButton(button),
                            evidence_note: "mouse-click-on-visible-prompt".to_string(),
                        });
                    }
                }
                _ => {}
            }
        }

        discovered
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingStatus {
    Unbound,
    Provisional,
    Candidate,
    Verified,
    RolledBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingRevisionRecord {
    pub revision: u32,
    pub trigger: BindingTrigger,
    pub status: BindingStatus,
    pub evidence_note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedBindingObservation {
    pub failed_revision: u32,
    pub failed_trigger: BindingTrigger,
    pub reason: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingRollbackReport {
    pub semantic_action: String,
    pub failed_revision: u32,
    pub restored_revision: Option<u32>,
    pub dependent_cards: Vec<String>,
}

/// Versioned binding entry retaining last-known-good verified revision, failed observations,
/// and dependent card IDs so broken mappings (e.g. after a scale change) roll back safely.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionedBindingSlot {
    pub semantic_action: String,
    pub active: BindingRevisionRecord,
    pub last_known_good: Option<BindingRevisionRecord>,
    pub failed_observations: Vec<FailedBindingObservation>,
    pub dependent_cards: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionedBindingRegistry {
    pub slots: BTreeMap<String, VersionedBindingSlot>,
}

impl VersionedBindingRegistry {
    pub fn propose_candidate(
        &mut self,
        semantic_action: &str,
        trigger: BindingTrigger,
        evidence_note: impl Into<String>,
        dependent_cards: &[&str],
    ) -> u32 {
        let deps: Vec<String> = dependent_cards.iter().map(|s| (*s).to_string()).collect();
        match self.slots.get_mut(semantic_action) {
            Some(slot) => {
                let next_rev = slot.active.revision + 1;
                slot.active = BindingRevisionRecord {
                    revision: next_rev,
                    trigger,
                    status: BindingStatus::Candidate,
                    evidence_note: evidence_note.into(),
                };
                for d in deps {
                    if !slot.dependent_cards.contains(&d) {
                        slot.dependent_cards.push(d);
                    }
                }
                next_rev
            }
            None => {
                self.slots.insert(
                    semantic_action.to_string(),
                    VersionedBindingSlot {
                        semantic_action: semantic_action.to_string(),
                        active: BindingRevisionRecord {
                            revision: 1,
                            trigger,
                            status: BindingStatus::Candidate,
                            evidence_note: evidence_note.into(),
                        },
                        last_known_good: None,
                        failed_observations: Vec::new(),
                        dependent_cards: deps,
                    },
                );
                1
            }
        }
    }

    pub fn promote_active_to_verified(&mut self, semantic_action: &str) -> bool {
        let Some(slot) = self.slots.get_mut(semantic_action) else {
            return false;
        };
        slot.active.status = BindingStatus::Verified;
        slot.last_known_good = Some(slot.active.clone());
        true
    }

    /// Retains the failed observation, restores `last_known_good` if available, and returns the
    /// exact list of cards depending on this binding.
    pub fn record_failure_and_rollback(
        &mut self,
        semantic_action: &str,
        reason: impl Into<String>,
        timestamp_ms: u64,
    ) -> Option<BindingRollbackReport> {
        let slot = self.slots.get_mut(semantic_action)?;
        let failed_rev = slot.active.revision;
        let failed_trigger = slot.active.trigger;
        slot.failed_observations.push(FailedBindingObservation {
            failed_revision: failed_rev,
            failed_trigger,
            reason: reason.into(),
            timestamp_ms,
        });

        let restored_revision = if let Some(lkg) = slot.last_known_good.clone() {
            slot.active = lkg.clone();
            Some(lkg.revision)
        } else {
            slot.active.status = BindingStatus::RolledBack;
            None
        };

        Some(BindingRollbackReport {
            semantic_action: semantic_action.to_string(),
            failed_revision: failed_rev,
            restored_revision,
            dependent_cards: slot.dependent_cards.clone(),
        })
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

    #[test]
    fn test_remapped_controls_and_vision_only_arrival_decompose_and_discover() {
        let mut trace = GenericDemonstrationTrace::new("EnvB_VisionOnly");
        let obs_start = ObservationSnapshot {
            timestamp_ms: 50.0,
            pose: None, // vision-only: no coordinates!
            prompt_text: None,
            zone: "Forest".into(),
            ..Default::default()
        };
        let obs_arrived = ObservationSnapshot {
            timestamp_ms: 550.0,
            pose: None,
            prompt_text: Some("Craft Bench".into()),
            zone: "Forest".into(),
            ..Default::default()
        };

        // Remapped: Up Arrow (0x26) to walk, Right Mouse (button 2) to interact.
        trace.record(50.0, InputEvent::KeyDown { key_code: 0x26 }, obs_start);
        trace.record(
            550.0,
            InputEvent::KeyUp { key_code: 0x26 },
            obs_arrived.clone(),
        );
        trace.record(
            650.0,
            InputEvent::MouseClick {
                x: 640,
                y: 360,
                button: 2,
            },
            obs_arrived,
        );

        let discovered = BindingDiscoveryEngine::discover_candidates(&trace);
        assert_eq!(discovered.len(), 2);
        assert_eq!(discovered[0].semantic_action, "MoveForward");
        assert_eq!(discovered[0].trigger, BindingTrigger::Key(0x26));
        assert_eq!(discovered[1].semantic_action, "Interact");
        assert_eq!(discovered[1].trigger, BindingTrigger::MouseButton(2));

        let profile = ControlBindingProfile {
            profile_id: "env-b".into(),
            move_forward: discovered[0].trigger,
            interact: discovered[1].trigger,
        };
        let prims = GenericAutoCardSynthesizer::decompose_with_profile(&trace, &profile);
        assert_eq!(prims.len(), 2);
        assert!(matches!(
            &prims[0],
            PrimitiveCommand::SoftPath(PathTarget::NearestEntity(name)) if name == "Craft Bench"
        ));
        assert!(matches!(
            &prims[1],
            PrimitiveCommand::Interact(InteractFilter::Contains(text)) if text == "Craft Bench"
        ));
    }

    #[test]
    fn test_binding_registry_retains_failure_rolls_back_to_lkg_and_lists_dependents() {
        let mut reg = VersionedBindingRegistry::default();
        let rev1 = reg.propose_candidate(
            "MoveForward",
            BindingTrigger::Key(0x26),
            "initial-demo",
            &["deck.approach", "deck.deliver"],
        );
        assert_eq!(rev1, 1);
        assert!(reg.promote_active_to_verified("MoveForward"));

        // New candidate after scale/remap breaks
        let rev2 = reg.propose_candidate(
            "MoveForward",
            BindingTrigger::Key(0x49),
            "scale-remap-candidate",
            &["deck.patrol"],
        );
        assert_eq!(rev2, 2);

        let report = reg
            .record_failure_and_rollback("MoveForward", "no-visual-motion-after-hold", 9999)
            .expect("rollback report");
        assert_eq!(report.failed_revision, 2);
        assert_eq!(report.restored_revision, Some(1));
        assert_eq!(
            report.dependent_cards,
            vec!["deck.approach", "deck.deliver", "deck.patrol"]
        );

        let slot = &reg.slots["MoveForward"];
        assert_eq!(slot.active.revision, 1);
        assert_eq!(slot.active.trigger, BindingTrigger::Key(0x26));
        assert_eq!(slot.active.status, BindingStatus::Verified);
        assert_eq!(slot.failed_observations.len(), 1);
        assert_eq!(slot.failed_observations[0].failed_revision, 2);
    }
}
