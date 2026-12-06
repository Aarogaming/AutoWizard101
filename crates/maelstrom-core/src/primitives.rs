//! `primitives`: Distilled, composable capability primitives for soft pathing,
//! parameterized world interaction, condition observation, and loop execution.
//!
//! Instead of duplicating state machines per minigame or quest, higher-level
//! cards, `RoutineGraph`s, and CLI commands compose these primitives.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.primitives.soft-path-and-interact",
        inputs: &["targets", "observations"],
        outputs: &["input-events", "phase"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::dispatch_supervisor::DispatchSupervisor;
use crate::safety_veto::{SafetyVetoFilter, SafetyVetoOutcome};
use crate::steering::Pose2D;
use crate::viewport_grid::GridPane3x3;
use crate::InputEvent;

/// Fixed-capacity stack-allocated event buffer for zero-allocation 60 FPS dispatch.
#[derive(Debug, Clone, PartialEq)]
pub struct EventBuffer {
    events: [Option<InputEvent>; 16],
    len: usize,
}

impl Default for EventBuffer {
    fn default() -> Self {
        Self {
            events: [
                None, None, None, None, None, None, None, None, None, None, None, None, None, None,
                None, None,
            ],
            len: 0,
        }
    }
}

impl EventBuffer {
    pub fn with_capacity(_cap: usize) -> Self {
        Self::default()
    }

    pub fn push(&mut self, ev: InputEvent) {
        if self.len < 16 {
            self.events[self.len] = Some(ev);
            self.len += 1;
        }
    }

    pub fn extend_slice(&mut self, slice: &[InputEvent]) {
        for ev in slice {
            self.push(ev.clone());
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn clear(&mut self) {
        for slot in &mut self.events[..self.len] {
            *slot = None;
        }
        self.len = 0;
    }

    pub fn to_vec(&self) -> Vec<InputEvent> {
        self.events[..self.len]
            .iter()
            .filter_map(|e| e.clone())
            .collect()
    }
}

/// Semantic or coordinate target for soft pathing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PathTarget {
    Coord { x: f64, y: f64, tolerance: f64 },
    Zone(String),
    Npc(String),
    NearestEntity(String),
}

/// Composable observation predicate used by loops, cards, and wait primitives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ObservePredicate {
    AlwaysTrue,
    InCombat,
    NotInCombat,
    HealthBelow(f64),
    ManaBelow(f64),
    EnergyAtLeast(u32),
    PromptContains(String),
    PaneColorMatch {
        pane: GridPane3x3,
        mean_b: u8,
        mean_g: u8,
        mean_r: u8,
        tolerance: u8,
    },
}

impl ObservePredicate {
    /// Evaluates the predicate against a lightweight observation snapshot.
    pub fn evaluate(
        &self,
        in_combat: bool,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        current_energy: u32,
        prompt_text: Option<&str>,
    ) -> bool {
        match self {
            Self::AlwaysTrue => true,
            Self::InCombat => in_combat,
            Self::NotInCombat => !in_combat,
            Self::HealthBelow(thresh) => health_ratio.map_or(false, |h| h < *thresh),
            Self::ManaBelow(thresh) => mana_ratio.map_or(false, |m| m < *thresh),
            Self::EnergyAtLeast(min_e) => current_energy >= *min_e,
            Self::PromptContains(needle) => prompt_text.map_or(false, |p| {
                p.to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
            }),
            Self::PaneColorMatch { .. } => false,
        }
    }
}

/// Filter for the parameterized `InteractPrimitive`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InteractFilter {
    AnyPrompt,
    Contains(String),
    /// A full, nonempty prompt title from the card.
    Exact(String),
}

impl InteractFilter {
    pub fn matches(&self, prompt_text: Option<&str>) -> bool {
        let Some(text) = prompt_text else {
            return false;
        };
        match self {
            Self::AnyPrompt => !text.is_empty(),
            Self::Exact(title) => !title.trim().is_empty() && text.eq_ignore_ascii_case(title),
            Self::Contains(needle) => text
                .to_ascii_lowercase()
                .contains(&needle.to_ascii_lowercase()),
        }
    }
}

/// Execution phase of `InteractPrimitive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InteractPhase {
    AwaitingPrompt,
    Dispatched,
    Vetoed,
}

/// Parameterized world-interaction primitive with built-in `SafetyVetoFilter`.
#[derive(Debug, Clone, PartialEq)]
pub struct InteractPrimitive {
    pub filter: InteractFilter,
    pub interact_key_code: u32,
    pub phase: InteractPhase,
}

impl InteractPrimitive {
    pub fn new(filter: InteractFilter) -> Self {
        Self {
            filter,
            interact_key_code: 0x58, // VK_X
            phase: InteractPhase::AwaitingPrompt,
        }
    }

    /// Steps the interact primitive: enforces `SafetyVetoFilter` unconditionally,
    /// then dispatches `VK_X` if `supervisor.may_dispatch` and `filter.matches`.
    pub fn step(
        &mut self,
        prompt_text: Option<&str>,
        supervisor: &DispatchSupervisor,
        safety_veto: &mut SafetyVetoFilter,
        verified: bool,
    ) -> Vec<InputEvent> {
        if let SafetyVetoOutcome::Vetoed { dismiss_events, .. } =
            safety_veto.evaluate_prompt(prompt_text)
        {
            self.phase = InteractPhase::Vetoed;
            return dismiss_events;
        }

        if !supervisor.may_dispatch(verified, false) {
            return Vec::new();
        }

        if self.filter.matches(prompt_text) {
            self.phase = InteractPhase::Dispatched;
            return vec![
                InputEvent::KeyDown {
                    key_code: self.interact_key_code,
                },
                InputEvent::KeyUp {
                    key_code: self.interact_key_code,
                },
            ];
        }

        Vec::new()
    }
}

/// Soft-pathing primitive that steers toward a `PathTarget` and auto-releases on pause.
#[derive(Debug, Clone, PartialEq)]
pub struct SoftPathTo {
    pub target: PathTarget,
    pub forward_key_code: u32,
    pub arrived: bool,
    pub holding_forward: bool,
}

impl SoftPathTo {
    pub fn new(target: PathTarget) -> Self {
        Self {
            target,
            forward_key_code: 0x57, // VK_W
            arrived: false,
            holding_forward: false,
        }
    }

    /// Steps soft pathing toward `target`, releasing `W` on arrival or supervisory pause.
    pub fn step(
        &mut self,
        pose: Option<&Pose2D>,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> Vec<InputEvent> {
        if !supervisor.may_dispatch(verified, false) {
            return self.release();
        }

        if let (PathTarget::Coord { x, y, tolerance }, Some(p)) = (&self.target, pose) {
            let dist = ((p.x - x).powi(2) + (p.y - y).powi(2)).sqrt();
            if dist <= *tolerance {
                self.arrived = true;
                return self.release();
            }
        }

        if !self.holding_forward {
            self.holding_forward = true;
            vec![InputEvent::KeyDown {
                key_code: self.forward_key_code,
            }]
        } else {
            Vec::new()
        }
    }

    pub fn release(&mut self) -> Vec<InputEvent> {
        if self.holding_forward {
            self.holding_forward = false;
            vec![InputEvent::KeyUp {
                key_code: self.forward_key_code,
            }]
        } else {
            Vec::new()
        }
    }
}

/// Composable command AST for CLI, cards, and loops.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PrimitiveCommand {
    SoftPath(PathTarget),
    Interact(InteractFilter),
    WaitUntil(ObservePredicate),
    RunCard(String),
    LoopUntil {
        condition: ObservePredicate,
        max_iterations: u32,
        body: Vec<PrimitiveCommand>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_supervisor::OperatingMode;

    fn active_supervisor() -> DispatchSupervisor {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        sup
    }

    #[test]
    fn test_interact_primitive_enforces_safety_veto_first() {
        let mut interact = InteractPrimitive::new(InteractFilter::AnyPrompt);
        let mut veto = SafetyVetoFilter::default();
        let sup = active_supervisor();

        let ev = interact.step(
            Some("Buy Energy Elixir (250 Crowns)"),
            &sup,
            &mut veto,
            true,
        );
        assert_eq!(interact.phase, InteractPhase::Vetoed);
        assert!(ev.contains(&InputEvent::KeyDown { key_code: 0x1B }));
        assert_eq!(veto.stats().total_crown_vetoes, 1);
    }

    #[test]
    fn test_interact_primitive_dispatches_on_matching_prompt() {
        let mut interact = InteractPrimitive::new(InteractFilter::Contains("Lotus".into()));
        let mut veto = SafetyVetoFilter::default();
        let sup = active_supervisor();

        let ev = interact.step(
            Some("Press X to Collect Black Lotus"),
            &sup,
            &mut veto,
            true,
        );
        assert_eq!(interact.phase, InteractPhase::Dispatched);
        assert!(ev.contains(&InputEvent::KeyDown { key_code: 0x58 }));
    }

    #[test]
    fn test_soft_path_arrives_and_releases_forward_key() {
        let mut path = SoftPathTo::new(PathTarget::Coord {
            x: 10.0,
            y: 0.0,
            tolerance: 2.0,
        });
        let sup = active_supervisor();

        let p_far = Pose2D {
            x: 0.0,
            y: 0.0,
            yaw_rad: 0.0,
        };
        let ev1 = path.step(Some(&p_far), &sup, true);
        assert!(ev1.contains(&InputEvent::KeyDown { key_code: 0x57 }));
        assert!(!path.arrived);

        let p_near = Pose2D {
            x: 9.0,
            y: 0.0,
            yaw_rad: 0.0,
        };
        let ev2 = path.step(Some(&p_near), &sup, true);
        assert!(path.arrived);
        assert!(ev2.contains(&InputEvent::KeyUp { key_code: 0x57 }));
    }

    #[test]
    fn test_observe_predicate_evaluation() {
        let pred = ObservePredicate::HealthBelow(0.3);
        assert!(pred.evaluate(true, Some(0.2), Some(1.0), 50, None));
        assert!(!pred.evaluate(true, Some(0.8), Some(1.0), 50, None));
    }
}
