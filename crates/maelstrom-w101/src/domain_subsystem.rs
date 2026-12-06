//! `domain_subsystem`: Composable, hierarchical trait architecture for W101 domain orchestrators.
//!
//! Replaces monolithic linear multiplexing with a polymorphic `DomainSubsystem` trait
//! and `SubsystemRegistry`. Enables:
//! 1. Zero-boilerplate addition of new minigames, crafting, and quest routines.
//! 2. Recursive nesting (e.g. a composite estate subsystem orchestrating child subsystems).
//! 3. Centralized `SafetyVetoFilter` enforcement before any subsystem executes.
//! 4. Unified telemetry aggregation across all active subsystems.

use alloc::boxed::Box;
use alloc::vec::Vec;

use maelstrom_core::data_service::{CallSpec, DataTopic, MasterRegistry, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.subsystem.arbitrate",
        inputs: &["perception-context", "supervisor", "safety-veto"],
        outputs: &["input-events", "telemetry"],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Resources,
            DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use crate::combat_turn_evaluator::{CombatCardCandidate, CombatPips, CombatantState};
use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::safety_veto::{SafetyVetoFilter, SafetyVetoOutcome};
use maelstrom_core::steering::Pose2D;
pub use maelstrom_core::subsystem::{
    Priority as SubsystemPriority, StepResult as SubsystemStepResult,
    Telemetry as SubsystemTelemetry,
};
use maelstrom_core::InputEvent;

use crate::bazaar_and_crafting_orchestrator::{
    BazaarAndCraftingOrchestrator, BazaarAndCraftingPhase,
};
use crate::castle_housing_and_plot_engine::{CastleHousingAndPlotEngine, HousingSessionPhase};
use crate::castle_magic_and_estate_orchestrator::{
    CastleMagicAndEstateOrchestrator, CastleMagicPhase,
};
use crate::combat_session_orchestrator::{CombatSessionOrchestrator, CombatSessionPhase};
use crate::fishing_session_orchestrator::{FishingSessionOrchestrator, FishingSessionPhase};
use crate::gardening_session_orchestrator::{GardeningSessionOrchestrator, GardeningSessionPhase};
use crate::pet_pavilion_orchestrator::{PetPavilionOrchestrator, PetTrainingPhase};
use crate::silver_chest_orchestrator::{SilverChestOrchestrator, SilverChestPhase};

/// Unified read-only perception snapshot passed to every `DomainSubsystem`.
#[derive(Debug, Clone, Copy)]
pub struct PerceptionContext<'a> {
    pub now_ms: f64,
    pub player_pose: Option<&'a Pose2D>,
    pub prompt_text: Option<&'a str>,
    pub in_combat: bool,
    pub is_loading: bool,
    pub health_ratio: Option<f64>,
    pub mana_ratio: Option<f64>,
    pub current_energy: u32,
    pub combat_pips: Option<&'a CombatPips>,
    pub combat_hand: Option<&'a [CombatCardCandidate]>,
    pub combat_player: Option<&'a CombatantState>,
    pub combat_enemies: Option<&'a [CombatantState]>,
    pub verified: bool,
}

/// Composable trait implemented by autonomous domain orchestrators.
pub trait DomainSubsystem: Send + Sync {
    /// Unique identifier for this subsystem.
    fn name(&self) -> &'static str;

    /// Evaluates execution priority for the current frame.
    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority;

    /// Advances the subsystem by one tick.
    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult;

    /// Emergency-stops the subsystem and emits key/button release events.
    fn stop(&mut self) -> Vec<InputEvent>;

    /// Returns current telemetry snapshot.
    fn telemetry(&self) -> SubsystemTelemetry;

    /// Takes the host's registry. Subsystems that call no capability ignore it.
    fn adopt_capabilities(&mut self, _registry: &MasterRegistry) {}
}

/// Hierarchical registry that arbitrates priority, enforces universal safety vetoes,
/// and aggregates telemetry across any number of registered `DomainSubsystem`s.
#[derive(Default)]
pub struct SubsystemRegistry {
    subsystems: Vec<Box<dyn DomainSubsystem>>,
    active_index: Option<usize>,
}

impl core::fmt::Debug for SubsystemRegistry {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SubsystemRegistry")
            .field("subsystem_count", &self.subsystems.len())
            .field("active_index", &self.active_index)
            .finish()
    }
}

impl SubsystemRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new `DomainSubsystem` into the priority arbiter.
    pub fn register(&mut self, subsystem: Box<dyn DomainSubsystem>) {
        self.subsystems.push(subsystem);
    }

    pub fn len(&self) -> usize {
        self.subsystems.len()
    }

    pub fn is_empty(&self) -> bool {
        self.subsystems.is_empty()
    }

    /// Executes the highest-priority subsystem after passing universal safety checks.
    ///
    /// If `safety_veto` intercepts a Crown Shop or prohibited prompt, all active
    /// subsystems are bypassed and `VK_ESCAPE` dismiss events are returned immediately.
    pub fn step_highest_priority(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
        safety_veto: &mut SafetyVetoFilter,
    ) -> Option<SubsystemStepResult> {
        if let SafetyVetoOutcome::Vetoed { dismiss_events, .. } =
            safety_veto.evaluate_prompt(ctx.prompt_text)
        {
            return Some(SubsystemStepResult {
                events: dismiss_events,
                consumed_tick: true,
                telemetry: SubsystemTelemetry {
                    subsystem_name: "safety_veto",
                    phase_label: "CrownBlockedDismissed",
                    actions_completed: safety_veto.stats().total_crown_vetoes,
                    is_active: true,
                },
            });
        }

        let mut best_idx = None;
        let mut best_prio = SubsystemPriority::Disabled;

        for (idx, sub) in self.subsystems.iter().enumerate() {
            let prio = sub.evaluate_priority(ctx);
            if prio > best_prio {
                best_prio = prio;
                best_idx = Some(idx);
            }
        }

        let idx = best_idx?;

        // If switching away from a previously active subsystem, cleanly disarm it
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

    /// Hands the host's registry to every registered subsystem.
    pub fn adopt_capabilities(&mut self, registry: &MasterRegistry) {
        for sub in &mut self.subsystems {
            sub.adopt_capabilities(registry);
        }
    }

    /// Aggregates telemetry across all registered subsystems.
    pub fn collect_telemetry(&self) -> Vec<SubsystemTelemetry> {
        self.subsystems.iter().map(|s| s.telemetry()).collect()
    }
}

/// Composite subsystem demonstrating recursive nesting of child subsystems.
pub struct CompositeDomainSubsystem {
    name: &'static str,
    children: SubsystemRegistry,
    safety_veto: SafetyVetoFilter,
}

impl CompositeDomainSubsystem {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            children: SubsystemRegistry::new(),
            safety_veto: SafetyVetoFilter::default(),
        }
    }

    pub fn add_child(&mut self, child: Box<dyn DomainSubsystem>) {
        self.children.register(child);
    }
}

impl DomainSubsystem for CompositeDomainSubsystem {
    fn name(&self) -> &'static str {
        self.name
    }

    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        let mut max_prio = SubsystemPriority::Disabled;
        for sub in &self.children.subsystems {
            let p = sub.evaluate_priority(ctx);
            if p > max_prio {
                max_prio = p;
            }
        }
        max_prio
    }

    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        self.children
            .step_highest_priority(ctx, supervisor, &mut self.safety_veto)
            .unwrap_or_else(|| SubsystemStepResult {
                events: Vec::new(),
                consumed_tick: false,
                telemetry: self.telemetry(),
            })
    }

    fn stop(&mut self) -> Vec<InputEvent> {
        self.children.stop_all()
    }

    fn adopt_capabilities(&mut self, registry: &MasterRegistry) {
        self.children.adopt_capabilities(registry);
    }

    fn telemetry(&self) -> SubsystemTelemetry {
        let child_telemetry = self.children.collect_telemetry();
        let active = child_telemetry.iter().any(|t| t.is_active);
        let actions: u32 = child_telemetry.iter().map(|t| t.actions_completed).sum();
        SubsystemTelemetry {
            subsystem_name: self.name,
            phase_label: if active {
                "ActiveComposite"
            } else {
                "Inactive"
            },
            actions_completed: actions,
            is_active: active,
        }
    }
}

/// Direct `DomainSubsystem` implementation for `CastleMagicAndEstateOrchestrator`.
impl DomainSubsystem for CastleMagicAndEstateOrchestrator {
    fn name(&self) -> &'static str {
        "castle_magic_estate"
    }

    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if ctx.in_combat || self.phase() == CastleMagicPhase::Inactive {
            SubsystemPriority::Disabled
        } else {
            SubsystemPriority::ActiveSession
        }
    }

    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let pos = ctx.player_pose.map(|p| (p.x, p.y, 0.0));
        let receipt = self.step(ctx.now_ms, pos, ctx.prompt_text, supervisor, ctx.verified);
        SubsystemStepResult {
            events: receipt.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }

    fn stop(&mut self) -> Vec<InputEvent> {
        self.stop()
    }

    fn telemetry(&self) -> SubsystemTelemetry {
        let phase_label = match self.phase() {
            CastleMagicPhase::Inactive => "Inactive",
            CastleMagicPhase::IdleMonitoring => "IdleMonitoring",
            CastleMagicPhase::NavigatingToTrigger => "NavigatingToTrigger",
            CastleMagicPhase::ActuatingTrigger => "ActuatingTrigger",
            CastleMagicPhase::AwaitingEstateZoneTransition => "AwaitingEstateZoneTransition",
            CastleMagicPhase::CrownBlockedDismissed => "CrownBlockedDismissed",
        };
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label,
            actions_completed: self.stats().total_triggers_actuated
                + self.stats().total_tapestry_teleports,
            is_active: self.phase() != CastleMagicPhase::Inactive,
        }
    }
}

/// Direct `DomainSubsystem` implementation for `GardeningSessionOrchestrator`.
impl DomainSubsystem for GardeningSessionOrchestrator {
    fn name(&self) -> &'static str {
        "gardening_session"
    }

    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if ctx.in_combat || self.phase() == GardeningSessionPhase::Inactive {
            SubsystemPriority::Disabled
        } else {
            SubsystemPriority::ActiveSession
        }
    }

    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let receipt = self.step(
            ctx.now_ms,
            ctx.current_energy,
            ctx.prompt_text,
            supervisor,
            ctx.verified,
        );
        SubsystemStepResult {
            events: receipt.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }

    fn stop(&mut self) -> Vec<InputEvent> {
        Vec::new()
    }

    fn telemetry(&self) -> SubsystemTelemetry {
        let phase_label = match self.phase() {
            GardeningSessionPhase::Inactive => "Inactive",
            GardeningSessionPhase::HarvestingCrops => "HarvestingCrops",
            GardeningSessionPhase::CuringPests => "CuringPests",
            GardeningSessionPhase::SatisfyingNeeds => "SatisfyingNeeds",
            GardeningSessionPhase::EnergyDepleted => "EnergyDepleted",
            GardeningSessionPhase::Completed => "Completed",
            _ => "Active",
        };
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label,
            actions_completed: self.stats().total_needs_satisfied
                + self.stats().total_mature_harvests
                + self.stats().total_elder_harvests,
            is_active: self.phase() != GardeningSessionPhase::Inactive,
        }
    }
}

impl DomainSubsystem for FishingSessionOrchestrator {
    fn name(&self) -> &'static str {
        "acoustic_fishing"
    }
    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if ctx.in_combat || self.phase() == FishingSessionPhase::Inactive {
            SubsystemPriority::Disabled
        } else {
            SubsystemPriority::ActiveSession
        }
    }
    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let s = self.step(
            ctx.now_ms,
            ctx.current_energy,
            None,
            None,
            false,
            supervisor,
            ctx.verified,
        );
        SubsystemStepResult {
            events: s.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }
    fn stop(&mut self) -> Vec<InputEvent> {
        self.stop()
    }
    fn telemetry(&self) -> SubsystemTelemetry {
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label: if self.phase() == FishingSessionPhase::Inactive {
                "Inactive"
            } else {
                "Active"
            },
            actions_completed: self.stats().fish_caught,
            is_active: self.phase() != FishingSessionPhase::Inactive,
        }
    }
}

impl DomainSubsystem for PetPavilionOrchestrator {
    fn name(&self) -> &'static str {
        "pet_pavilion"
    }
    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if ctx.in_combat || self.phase() == PetTrainingPhase::Inactive {
            SubsystemPriority::Disabled
        } else {
            SubsystemPriority::ActiveSession
        }
    }
    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let s = self.step(
            ctx.now_ms,
            ctx.current_energy,
            false,
            false,
            false,
            supervisor,
            ctx.verified,
        );
        SubsystemStepResult {
            events: s.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }
    fn stop(&mut self) -> Vec<InputEvent> {
        self.stop()
    }
    fn telemetry(&self) -> SubsystemTelemetry {
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label: if self.phase() == PetTrainingPhase::Inactive {
                "Inactive"
            } else {
                "Active"
            },
            actions_completed: self.total_runs_completed(),
            is_active: self.phase() != PetTrainingPhase::Inactive,
        }
    }
}

impl DomainSubsystem for SilverChestOrchestrator {
    fn name(&self) -> &'static str {
        "silver_chest"
    }
    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if ctx.in_combat || *self.phase() == SilverChestPhase::Inactive {
            SubsystemPriority::Disabled
        } else {
            SubsystemPriority::ActiveSession
        }
    }
    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let s = self.step(ctx.now_ms, false, false, supervisor, ctx.verified);
        SubsystemStepResult {
            events: s.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }
    fn stop(&mut self) -> Vec<InputEvent> {
        self.stop()
    }
    fn telemetry(&self) -> SubsystemTelemetry {
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label: if *self.phase() == SilverChestPhase::Inactive {
                "Inactive"
            } else {
                "Active"
            },
            actions_completed: self.total_chests_opened(),
            is_active: *self.phase() != SilverChestPhase::Inactive,
        }
    }
}

impl DomainSubsystem for BazaarAndCraftingOrchestrator {
    fn name(&self) -> &'static str {
        "bazaar_and_crafting"
    }
    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if ctx.in_combat || self.phase() == BazaarAndCraftingPhase::Inactive {
            SubsystemPriority::Disabled
        } else {
            SubsystemPriority::ActiveSession
        }
    }
    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let s = self.step(
            ctx.now_ms,
            ctx.prompt_text,
            None,
            None,
            supervisor,
            ctx.verified,
        );
        SubsystemStepResult {
            events: s.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }
    fn stop(&mut self) -> Vec<InputEvent> {
        Vec::new()
    }
    fn telemetry(&self) -> SubsystemTelemetry {
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label: if self.phase() == BazaarAndCraftingPhase::Inactive {
                "Inactive"
            } else {
                "Active"
            },
            actions_completed: self.stats().total_items_crafted,
            is_active: self.phase() != BazaarAndCraftingPhase::Inactive,
        }
    }
}

impl DomainSubsystem for CastleHousingAndPlotEngine {
    fn name(&self) -> &'static str {
        "castle_housing_plot"
    }
    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if ctx.in_combat || self.phase() == HousingSessionPhase::Inactive {
            SubsystemPriority::Disabled
        } else {
            SubsystemPriority::ActiveSession
        }
    }
    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let s = self.step(
            ctx.now_ms,
            ctx.current_energy,
            ctx.prompt_text,
            None,
            supervisor,
            ctx.verified,
        );
        SubsystemStepResult {
            events: s.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }
    fn stop(&mut self) -> Vec<InputEvent> {
        Vec::new()
    }
    fn telemetry(&self) -> SubsystemTelemetry {
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label: if self.phase() == HousingSessionPhase::Inactive {
                "Inactive"
            } else {
                "Active"
            },
            actions_completed: self.stats().total_plots_tilled + self.stats().total_seeds_planted,
            is_active: self.phase() != HousingSessionPhase::Inactive,
        }
    }
}

impl DomainSubsystem for CombatSessionOrchestrator {
    fn name(&self) -> &'static str {
        "turn_based_combat"
    }
    fn evaluate_priority(&self, ctx: &PerceptionContext<'_>) -> SubsystemPriority {
        if ctx.in_combat {
            SubsystemPriority::CriticalCombat
        } else {
            SubsystemPriority::Disabled
        }
    }
    fn step(
        &mut self,
        ctx: &PerceptionContext<'_>,
        supervisor: &DispatchSupervisor,
    ) -> SubsystemStepResult {
        let s = self.step(
            ctx.now_ms,
            ctx.in_combat,
            ctx.health_ratio,
            ctx.combat_pips,
            ctx.combat_hand,
            ctx.combat_player,
            ctx.combat_enemies,
            supervisor,
            ctx.verified,
        );
        SubsystemStepResult {
            events: s.events,
            consumed_tick: true,
            telemetry: self.telemetry(),
        }
    }
    fn stop(&mut self) -> Vec<InputEvent> {
        self.abort()
    }
    fn adopt_capabilities(&mut self, registry: &MasterRegistry) {
        self.set_capabilities(registry.clone());
    }
    fn telemetry(&self) -> SubsystemTelemetry {
        SubsystemTelemetry {
            subsystem_name: self.name(),
            phase_label: if self.phase() == CombatSessionPhase::Inactive {
                "Inactive"
            } else {
                "InCombat"
            },
            actions_completed: self.current_round(),
            is_active: self.phase() != CombatSessionPhase::Inactive,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::castle_magic_and_estate_orchestrator::{CastleMagicConfig, TapestryTeleport};
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    fn setup_supervisor() -> DispatchSupervisor {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        sup
    }

    fn default_ctx(now_ms: f64, prompt_text: Option<&str>) -> PerceptionContext<'_> {
        PerceptionContext {
            now_ms,
            player_pose: None,
            prompt_text,
            in_combat: false,
            is_loading: false,
            health_ratio: Some(1.0),
            mana_ratio: Some(1.0),
            current_energy: 50,
            combat_pips: None,
            combat_hand: None,
            combat_player: None,
            combat_enemies: None,
            verified: true,
        }
    }

    #[test]
    fn test_registry_priority_and_universal_safety_veto() {
        let mut registry = SubsystemRegistry::new();
        let mut veto = SafetyVetoFilter::default();
        let supervisor = setup_supervisor();

        let mut magic = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
        magic.add_tapestry(TapestryTeleport::new(
            1,
            "Tapestry to Commons",
            "Commons",
            "Wizard City",
            (0.0, 0.0, 0.0),
        ));
        magic.start();
        let _ = magic.start_tapestry_teleport(1, 100.0);

        registry.register(Box::new(magic));

        // 1. Crown prompt intercepted BEFORE subsystem executes
        let crown_ctx = default_ctx(100.0, Some("Buy Housing Elixir (250 Crowns)"));
        let res = registry
            .step_highest_priority(&crown_ctx, &supervisor, &mut veto)
            .unwrap();
        assert_eq!(res.telemetry.subsystem_name, "safety_veto");
        assert!(res.events.contains(&InputEvent::KeyDown { key_code: 0x1B }));
        assert_eq!(veto.stats().total_crown_vetoes, 1);

        // 2. Normal tick executes registered CastleMagic subsystem
        let normal_ctx = default_ctx(200.0, None);
        let res2 = registry
            .step_highest_priority(&normal_ctx, &supervisor, &mut veto)
            .unwrap();
        assert_eq!(res2.telemetry.subsystem_name, "castle_magic_estate");
        assert!(res2
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));
    }

    #[test]
    fn test_recursive_composite_subsystem_nesting() {
        let mut root = SubsystemRegistry::new();
        let mut veto = SafetyVetoFilter::default();
        let supervisor = setup_supervisor();

        let mut composite = CompositeDomainSubsystem::new("estate_composite");
        let mut magic = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
        magic.add_tapestry(TapestryTeleport::new(
            2,
            "Tapestry to Caliburn",
            "Caliburn",
            "Avalon",
            (0.0, 0.0, 0.0),
        ));
        magic.start();
        let _ = magic.start_tapestry_teleport(2, 100.0);

        composite.add_child(Box::new(magic));
        root.register(Box::new(composite));

        let ctx = default_ctx(100.0, None);
        let res = root
            .step_highest_priority(&ctx, &supervisor, &mut veto)
            .unwrap();
        assert!(res.consumed_tick);
        assert!(res.events.contains(&InputEvent::KeyDown { key_code: 0x58 }));
        assert_eq!(root.collect_telemetry().len(), 1);
        assert!(root.collect_telemetry()[0].is_active);
    }
}
