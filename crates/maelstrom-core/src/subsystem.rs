//! `subsystem`: Game-neutral priority-arbitrated subsystem trait and registry.
//!
//! Hoisted from `maelstrom-w101::domain_subsystem` (Stage 1 of `maelstrom-w101` extraction)
//! with clean, stutter-free names (`Priority`, `Telemetry`, `StepResult`, `Subsystem<Ctx>`,
//! `Registry<Ctx>`).
//!
//! # Safety Invariants
//! - **Kernel ring (`0/0/0` GlassBox):** `#![forbid(unsafe_code)]`, zero ambient authority,
//!   zero non-test `unwrap`/`expect`.
//! - **Universal safety preemption:** `Registry::step_highest_priority` evaluates
//!   [`SafetyVetoFilter`] *before* any registered subsystem executes.
//! - **Clean handoff:** Switching from a previously active subsystem to a higher-priority
//!   subsystem calls `stop()` on the outgoing subsystem first so held keys/buttons are released.

#![forbid(unsafe_code)]

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.subsystems.arbitration",
        inputs: &["subsystem-steps"],
        outputs: &["arbitrated-step"],
        subscribes: &[crate::data_service::DataTopic::Actions, crate::data_service::DataTopic::Intent],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::boxed::Box;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::dispatch_supervisor::DispatchSupervisor;
use crate::safety_veto::{SafetyVetoFilter, SafetyVetoOutcome};
use crate::InputEvent;

/// Priority tiers governing which subsystem wins execution on a given tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Priority {
    /// Subsystem is inactive or inapplicable to the current observation.
    Disabled = 0,
    /// Passive background monitoring or low-priority idle tasks.
    BackgroundIdle = 10,
    /// Opportunistic world interactions (reagents, chests, pickups).
    WorldInteract = 20,
    /// Dedicated active session (farming, crafting, gardening, minigame).
    ActiveSession = 30,
    /// Critical combat or hazard preemption.
    CriticalCombat = 40,
}

/// Unified telemetry record emitted by any [`Subsystem`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Telemetry {
    /// Stable static subsystem identifier.
    pub subsystem_name: &'static str,
    /// Human-readable active phase label.
    pub phase_label: &'static str,
    /// Cumulative bounded actions completed.
    pub actions_completed: u32,
    /// Whether this subsystem is currently active.
    pub is_active: bool,
}

/// Result produced by stepping a [`Subsystem`].
#[derive(Debug, Clone, PartialEq)]
pub struct StepResult {
    /// Bounded input events emitted by this step.
    pub events: Vec<InputEvent>,
    /// Whether this subsystem consumed the tick.
    pub consumed_tick: bool,
    /// Current telemetry snapshot.
    pub telemetry: Telemetry,
}

/// Composable trait implemented by autonomous domain orchestrators for any game context `Ctx`.
pub trait Subsystem<Ctx>: Send + Sync {
    /// Unique static identifier for this subsystem.
    fn name(&self) -> &'static str;

    /// Evaluates execution priority for the current frame.
    fn evaluate_priority(&self, ctx: &Ctx) -> Priority;

    /// Advances the subsystem by one tick.
    fn step(&mut self, ctx: &Ctx, supervisor: &DispatchSupervisor) -> StepResult;

    /// Emergency-stops the subsystem and emits key/button release events.
    fn stop(&mut self) -> Vec<InputEvent>;

    /// Returns current telemetry snapshot.
    fn telemetry(&self) -> Telemetry;
}

/// Hierarchical registry that arbitrates priority, enforces universal safety vetoes,
/// and aggregates telemetry across any number of registered [`Subsystem`]s.
pub struct Registry<Ctx> {
    subsystems: Vec<Box<dyn Subsystem<Ctx>>>,
    active_index: Option<usize>,
}

impl<Ctx> Default for Registry<Ctx> {
    fn default() -> Self {
        Self {
            subsystems: Vec::new(),
            active_index: None,
        }
    }
}

impl<Ctx> core::fmt::Debug for Registry<Ctx> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Registry")
            .field("subsystem_count", &self.subsystems.len())
            .field("active_index", &self.active_index)
            .finish()
    }
}

impl<Ctx> Registry<Ctx> {
    /// Constructs an empty subsystem registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new [`Subsystem`] into the priority arbiter.
    pub fn register(&mut self, subsystem: Box<dyn Subsystem<Ctx>>) {
        self.subsystems.push(subsystem);
    }

    /// Number of registered subsystems.
    pub fn len(&self) -> usize {
        self.subsystems.len()
    }

    /// Returns `true` when no subsystems are registered.
    pub fn is_empty(&self) -> bool {
        self.subsystems.is_empty()
    }

    /// Executes the highest-priority subsystem after passing universal safety checks.
    ///
    /// If `safety_veto` intercepts a prohibited prompt (e.g. Crown Shop), all active
    /// subsystems are bypassed and dismiss events are returned immediately.
    pub fn step_highest_priority(
        &mut self,
        ctx: &Ctx,
        prompt_text: Option<&str>,
        supervisor: &DispatchSupervisor,
        safety_veto: &mut SafetyVetoFilter,
    ) -> Option<StepResult> {
        if let SafetyVetoOutcome::Vetoed { dismiss_events, .. } =
            safety_veto.evaluate_prompt(prompt_text)
        {
            return Some(StepResult {
                events: dismiss_events,
                consumed_tick: true,
                telemetry: Telemetry {
                    subsystem_name: "safety_veto",
                    phase_label: "CrownBlockedDismissed",
                    actions_completed: safety_veto.stats().total_crown_vetoes,
                    is_active: true,
                },
            });
        }

        let mut best_idx = None;
        let mut best_prio = Priority::Disabled;

        for (idx, sub) in self.subsystems.iter().enumerate() {
            let prio = sub.evaluate_priority(ctx);
            if prio > best_prio {
                best_prio = prio;
                best_idx = Some(idx);
            }
        }

        let idx = best_idx?;

        // Cleanly disarm previously active subsystem before switching.
        let mut events = Vec::new();
        if let Some(prev) = self.active_index {
            if prev != idx {
                events.extend(self.subsystems[prev].stop());
            }
        }
        self.active_index = Some(idx);

        let mut result = self.subsystems[idx].step(ctx, supervisor);
        if !events.is_empty() {
            events.extend(result.events);
            result.events = events;
        }
        Some(result)
    }

    /// Stops all registered subsystems and collects cleanup events.
    pub fn stop_all(&mut self) -> Vec<InputEvent> {
        let mut events = Vec::new();
        for sub in &mut self.subsystems {
            events.extend(sub.stop());
        }
        self.active_index = None;
        events
    }

    /// Aggregates telemetry across all registered subsystems.
    pub fn collect_telemetry(&self) -> Vec<Telemetry> {
        self.subsystems.iter().map(|s| s.telemetry()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummySub {
        name: &'static str,
        prio: Priority,
        stopped: bool,
    }

    impl Subsystem<()> for DummySub {
        fn name(&self) -> &'static str {
            self.name
        }

        fn evaluate_priority(&self, _ctx: &()) -> Priority {
            self.prio
        }

        fn step(&mut self, _ctx: &(), _supervisor: &DispatchSupervisor) -> StepResult {
            StepResult {
                events: Vec::new(),
                consumed_tick: true,
                telemetry: self.telemetry(),
            }
        }

        fn stop(&mut self) -> Vec<InputEvent> {
            self.stopped = true;
            Vec::new()
        }

        fn telemetry(&self) -> Telemetry {
            Telemetry {
                subsystem_name: self.name,
                phase_label: "Active",
                actions_completed: 1,
                is_active: true,
            }
        }
    }

    #[test]
    fn registry_picks_highest_priority_and_vetoes_prohibited_prompt() {
        let mut reg: Registry<()> = Registry::new();
        reg.register(Box::new(DummySub {
            name: "idle",
            prio: Priority::BackgroundIdle,
            stopped: false,
        }));
        reg.register(Box::new(DummySub {
            name: "combat",
            prio: Priority::CriticalCombat,
            stopped: false,
        }));

        let sup = DispatchSupervisor::new(crate::dispatch_supervisor::OperatingMode::Normal);
        let mut veto = SafetyVetoFilter::default();

        let res = reg
            .step_highest_priority(&(), None, &sup, &mut veto)
            .unwrap();
        assert_eq!(res.telemetry.subsystem_name, "combat");

        let vetoed = reg
            .step_highest_priority(&(), Some("Buy Crowns Now!"), &sup, &mut veto)
            .unwrap();
        assert_eq!(vetoed.telemetry.subsystem_name, "safety_veto");
    }
}
