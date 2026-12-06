//! `castle_magic_and_estate_orchestrator`: Autonomous Castle Magic scripting,
//! activator/reflector automation, housing tapestries, and estate zone transitions.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Castle Magic State Machines: Models player proximity triggers, lever switches,
//!    pressure plates, and periodic timer boxes with zero-energy continuous automation.
//! 2. Estate Fast-Travel: Coordinates housing tapestries and world teleporters (e.g. Red Barn
//!    Farm exterior gardening grounds vs interior craft rooms).
//! 3. Supervisory Pause & Zero Dangling Inputs: Re-checks supervisor dispatches and releases
//!    all movement and interaction keys upon pause.
//! 4. Strict Crown Purchase Rejection: Automatically intercepts and escapes (`VK_ESCAPE` / 0x1B)
//!    any Crown Shop Castle Magic pack purchase, housing expansion elixir, or timer speedup.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::f64;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::InputEvent;

use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProviderMut, DataTopic, ModuleRegistry,
};

/// The `w101.housing.castle-magic` capability: advance the castle magic session by one step.
pub struct CastleMagicStep;

/// The arguments of [`CastleMagicAndEstateOrchestrator::step`].
pub struct CastleMagicStepRequest<'a> {
    pub now_ms: f64,
    pub player_pos: Option<(f64, f64, f64)>,
    pub prompt_text: Option<&'a str>,
    pub supervisor: &'a DispatchSupervisor,
    pub verified: bool,
}

impl Capability for CastleMagicStep {
    const ID: &'static str = "w101.housing.castle-magic";
    type Request<'a> = CastleMagicStepRequest<'a>;
    type Response = CastleMagicStepReceipt;
}

impl CapabilityProviderMut<CastleMagicStep> for CastleMagicAndEstateOrchestrator {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke_mut(&mut self, r: CastleMagicStepRequest<'_>) -> CastleMagicStepReceipt {
        self.step(
            r.now_ms,
            r.player_pos,
            r.prompt_text,
            r.supervisor,
            r.verified,
        )
    }
}

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[
        CallSpec {
            capability: "w101.housing.castle-magic",
            inputs: &["player-position", "prompt-text", "supervisor"],
            outputs: &["input-events"],
            subscribes: &[DataTopic::Context, DataTopic::Governance],
            publishes: &[],
        },
        CallSpec {
            capability: "w101.housing.tapestry-travel",
            inputs: &["tapestry-id", "supervisor"],
            outputs: &["input-events"],
            subscribes: &[DataTopic::Context, DataTopic::Governance],
            publishes: &[],
        },
    ],
    calls: &[],
};

/// Types of Castle Magic triggers placed in housing estates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MagicTriggerType {
    /// Detects player proximity when player distance is <= `detection_radius`.
    ProximityDetector { detection_radius: f64 },
    /// Requires direct interaction pulse ('X' / 0x58) when player is nearby.
    LeverSwitch,
    /// Activates when player steps onto or walks through bounds.
    PressurePlate,
    /// Emits periodic signals every `period_ms` milliseconds.
    TimerBox { period_ms: f64, repeat: bool },
}

/// Target action performed when a Castle Magic activator fires.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MagicActionKind {
    /// Toggles target item visibility.
    SetVisibility { visible: bool },
    /// Changes scale of target item.
    SetScale { scale_factor: f64 },
    /// Moves target item towards destination position at specified speed.
    MoveTo {
        target_pos: (f64, f64, f64),
        speed: f64,
    },
    /// Rotates target item to target yaw angle in radians.
    RotateTo { yaw_rad: f64 },
    /// Teleports player to designated estate zone or anchor point.
    TeleportPlayerTo {
        estate_zone: String,
        spawn_point: (f64, f64, f64),
    },
}

/// A registered Castle Magic entity on the estate grounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MagicItemEntity {
    pub entity_id: u64,
    pub name: String,
    pub position: (f64, f64, f64),
    pub trigger: Option<MagicTriggerType>,
    pub actions: Vec<MagicActionKind>,
    pub is_active: bool,
    pub last_trigger_time_ms: f64,
}

impl MagicItemEntity {
    pub fn new(
        entity_id: u64,
        name: &str,
        position: (f64, f64, f64),
        trigger: Option<MagicTriggerType>,
    ) -> Self {
        Self {
            entity_id,
            name: name.to_string(),
            position,
            trigger,
            actions: Vec::new(),
            is_active: false,
            last_trigger_time_ms: 0.0,
        }
    }

    pub fn with_action(mut self, action: MagicActionKind) -> Self {
        self.actions.push(action);
        self
    }
}

/// Recognised estate zones for fast-travel and gardening synergy.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EstateZone {
    /// Primary agricultural estate granting +20% gardening growth speed to all plants.
    RedBarnFarmExterior,
    RedBarnFarmInterior,
    MassiveFantasyPalace,
    BotanicalGardens,
    DormRoom,
    CustomEstate(String),
}

impl EstateZone {
    pub fn as_str(&self) -> &str {
        match self {
            EstateZone::RedBarnFarmExterior => "Red Barn Farm Exterior",
            EstateZone::RedBarnFarmInterior => "Red Barn Farm Interior",
            EstateZone::MassiveFantasyPalace => "Massive Fantasy Palace",
            EstateZone::BotanicalGardens => "Botanical Gardens",
            EstateZone::DormRoom => "Dorm Room",
            EstateZone::CustomEstate(name) => name.as_str(),
        }
    }
}

/// Housing Teleport Tapestry placed on estate walls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TapestryTeleport {
    pub tapestry_id: u64,
    pub name: String,
    pub destination_zone: String,
    pub world: String,
    pub position: (f64, f64, f64),
}

impl TapestryTeleport {
    pub fn new(
        tapestry_id: u64,
        name: &str,
        destination_zone: &str,
        world: &str,
        position: (f64, f64, f64),
    ) -> Self {
        Self {
            tapestry_id,
            name: name.to_string(),
            destination_zone: destination_zone.to_string(),
            world: world.to_string(),
            position,
        }
    }
}

/// Active operational phase of the Castle Magic and Estate Orchestrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CastleMagicPhase {
    /// Orchestrator is inactive.
    Inactive,
    /// Passively monitoring triggers, timer boxes, and player proximity.
    IdleMonitoring,
    /// Player navigating towards a lever switch or activator.
    NavigatingToTrigger,
    /// Actuating a lever, pressure plate, or tapestry interact.
    ActuatingTrigger,
    /// Fast-travel tapestry activated; awaiting estate zone transition.
    AwaitingEstateZoneTransition,
    /// Crown Shop purchase modal detected and dismissed.
    CrownBlockedDismissed,
}

/// Performance and telemetry metrics for Castle Magic operations.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastleMagicStats {
    pub total_triggers_actuated: u32,
    pub total_magic_actions_fired: u32,
    pub total_tapestry_teleports: u32,
    pub total_estate_transitions: u32,
    pub total_crown_purchases_blocked: u32,
}

/// Step receipt returned on each Castle Magic cycle tick.
#[derive(Debug, Clone, PartialEq)]
pub struct CastleMagicStepReceipt {
    pub phase: CastleMagicPhase,
    pub events: Vec<InputEvent>,
    pub triggered_actions: Vec<MagicActionKind>,
    pub crown_blocked: bool,
}

/// Configuration settings for the Castle Magic and Estate Orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CastleMagicConfig {
    /// Key code to interact with levers/tapestries (default: 'X' / 0x58).
    pub interact_key_code: u32,
    /// Key code to confirm / pulse triggers (default: Space / 0x20).
    pub confirm_key_code: u32,
    /// Key code to dismiss Crown purchase popups (default: VK_ESCAPE / 0x1B).
    pub dismiss_key_code: u32,
    /// Proximity threshold to trigger levers/switches (default: 3.5 units).
    pub interact_proximity_threshold: f64,
    /// Cooldown between consecutive magic trigger pulses (default: 500 ms).
    pub trigger_debounce_ms: f64,
    /// Timeout for estate zone loading transitions (default: 8000 ms).
    pub transition_timeout_ms: f64,
}

impl Default for CastleMagicConfig {
    fn default() -> Self {
        Self {
            interact_key_code: 0x58, // VK_X
            confirm_key_code: 0x20,  // VK_SPACE
            dismiss_key_code: 0x1B,  // VK_ESCAPE
            interact_proximity_threshold: 3.5,
            trigger_debounce_ms: 500.0,
            transition_timeout_ms: 8000.0,
        }
    }
}

/// Autonomous executive managing Castle Magic routines, triggers, and estate navigation.
#[derive(Debug, Clone)]
pub struct CastleMagicAndEstateOrchestrator {
    config: CastleMagicConfig,
    phase: CastleMagicPhase,
    magic_items: BTreeMap<u64, MagicItemEntity>,
    tapestries: BTreeMap<u64, TapestryTeleport>,
    current_estate_zone: EstateZone,
    active_tapestry_target: Option<u64>,
    transition_start_time_ms: f64,
    last_action_time_ms: f64,
    stats: CastleMagicStats,
}

impl CastleMagicAndEstateOrchestrator {
    /// Constructs a new `CastleMagicAndEstateOrchestrator`.
    pub fn new(config: CastleMagicConfig) -> Self {
        Self {
            config,
            phase: CastleMagicPhase::Inactive,
            magic_items: BTreeMap::new(),
            tapestries: BTreeMap::new(),
            current_estate_zone: EstateZone::RedBarnFarmExterior,
            active_tapestry_target: None,
            transition_start_time_ms: 0.0,
            last_action_time_ms: 0.0,
            stats: CastleMagicStats::default(),
        }
    }

    /// Starts active Castle Magic monitoring.
    pub fn start(&mut self) {
        self.phase = CastleMagicPhase::IdleMonitoring;
    }

    /// Stops Castle Magic monitoring and releases any active state.
    pub fn stop(&mut self) -> Vec<InputEvent> {
        self.phase = CastleMagicPhase::Inactive;
        self.active_tapestry_target = None;
        vec![
            InputEvent::KeyUp {
                key_code: self.config.interact_key_code,
            },
            InputEvent::KeyUp {
                key_code: self.config.confirm_key_code,
            },
        ]
    }

    pub fn phase(&self) -> CastleMagicPhase {
        self.phase
    }

    pub fn stats(&self) -> &CastleMagicStats {
        &self.stats
    }

    pub fn current_estate_zone(&self) -> &EstateZone {
        &self.current_estate_zone
    }

    pub fn set_current_estate_zone(&mut self, zone: EstateZone) {
        self.current_estate_zone = zone;
    }

    pub fn add_magic_item(&mut self, item: MagicItemEntity) {
        self.magic_items.insert(item.entity_id, item);
    }

    pub fn get_magic_item(&self, entity_id: u64) -> Option<&MagicItemEntity> {
        self.magic_items.get(&entity_id)
    }

    pub fn get_magic_item_mut(&mut self, entity_id: u64) -> Option<&mut MagicItemEntity> {
        self.magic_items.get_mut(&entity_id)
    }

    pub fn add_tapestry(&mut self, tapestry: TapestryTeleport) {
        self.tapestries.insert(tapestry.tapestry_id, tapestry);
    }

    pub fn tapestry_count(&self) -> usize {
        self.tapestries.len()
    }

    /// Initiates fast-travel teleport via a registered wall tapestry.
    pub fn start_tapestry_teleport(
        &mut self,
        tapestry_id: u64,
        now_ms: f64,
    ) -> Result<(), &'static str> {
        if !self.tapestries.contains_key(&tapestry_id) {
            return Err("Tapestry not registered on estate");
        }
        self.phase = CastleMagicPhase::ActuatingTrigger;
        self.active_tapestry_target = Some(tapestry_id);
        self.transition_start_time_ms = now_ms;
        Ok(())
    }

    /// Confirms arrival at new estate zone.
    pub fn confirm_zone_transition(&mut self, new_zone: EstateZone) {
        self.current_estate_zone = new_zone;
        self.stats.total_estate_transitions += 1;
        self.active_tapestry_target = None;
        if self.phase == CastleMagicPhase::AwaitingEstateZoneTransition {
            self.phase = CastleMagicPhase::IdleMonitoring;
        }
    }

    /// Main orchestration step executing trigger checks, tapestry teleports, and Crown exclusions.
    pub fn step(
        &mut self,
        now_ms: f64,
        player_pos: Option<(f64, f64, f64)>,
        prompt_text: Option<&str>,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> CastleMagicStepReceipt {
        // 1. Hard Crown Shop Purchase Exclusion
        if let Some(text) = prompt_text {
            let lower = text.to_ascii_lowercase();
            if lower.contains("crowns")
                || lower.contains("buy castle magic")
                || lower.contains("housing elixir")
                || lower.contains("unlock housing")
            {
                self.stats.total_crown_purchases_blocked += 1;
                self.phase = CastleMagicPhase::CrownBlockedDismissed;
                return CastleMagicStepReceipt {
                    phase: self.phase,
                    events: vec![
                        InputEvent::KeyDown {
                            key_code: self.config.dismiss_key_code, // VK_ESCAPE
                        },
                        InputEvent::KeyUp {
                            key_code: self.config.dismiss_key_code,
                        },
                    ],
                    triggered_actions: Vec::new(),
                    crown_blocked: true,
                };
            }
        }

        // 2. Supervisory Safety Gating
        if !supervisor.may_dispatch(verified, false) {
            return CastleMagicStepReceipt {
                phase: self.phase,
                events: vec![
                    InputEvent::KeyUp {
                        key_code: self.config.interact_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.confirm_key_code,
                    },
                ],
                triggered_actions: Vec::new(),
                crown_blocked: false,
            };
        }

        let mut events = Vec::new();
        let mut triggered_actions = Vec::new();

        // 3. Handle Active Tapestry Fast-Travel Dispatch
        if let Some(tapestry_id) = self.active_tapestry_target {
            if self.phase == CastleMagicPhase::ActuatingTrigger {
                if let Some(_tap) = self.tapestries.get(&tapestry_id) {
                    events.push(InputEvent::KeyDown {
                        key_code: self.config.interact_key_code, // VK_X
                    });
                    events.push(InputEvent::KeyUp {
                        key_code: self.config.interact_key_code,
                    });
                    self.stats.total_tapestry_teleports += 1;
                    self.phase = CastleMagicPhase::AwaitingEstateZoneTransition;
                    self.last_action_time_ms = now_ms;
                }
            } else if self.phase == CastleMagicPhase::AwaitingEstateZoneTransition {
                // Check transition timeout
                if now_ms - self.transition_start_time_ms > self.config.transition_timeout_ms {
                    // Reset to idle if transition timed out
                    self.active_tapestry_target = None;
                    self.phase = CastleMagicPhase::IdleMonitoring;
                }
            }
            return CastleMagicStepReceipt {
                phase: self.phase,
                events,
                triggered_actions,
                crown_blocked: false,
            };
        }

        // 4. Idle Monitoring & Castle Magic Trigger Evaluation
        if self.phase == CastleMagicPhase::Inactive {
            return CastleMagicStepReceipt {
                phase: self.phase,
                events,
                triggered_actions,
                crown_blocked: false,
            };
        }

        let debounce_ready = now_ms - self.last_action_time_ms >= self.config.trigger_debounce_ms;

        // Iterate through registered Castle Magic entities
        for item in self.magic_items.values_mut() {
            if let Some(ref trigger) = item.trigger {
                let mut should_fire = false;

                match trigger {
                    MagicTriggerType::ProximityDetector { detection_radius } => {
                        if let Some(pos) = player_pos {
                            let dist_3d = ((pos.0 - item.position.0).powi(2)
                                + (pos.1 - item.position.1).powi(2)
                                + (pos.2 - item.position.2).powi(2))
                            .sqrt();
                            if dist_3d <= *detection_radius {
                                should_fire = true;
                            }
                        }
                    }
                    MagicTriggerType::PressurePlate => {
                        if let Some(pos) = player_pos {
                            let dist_2d = ((pos.0 - item.position.0).powi(2)
                                + (pos.1 - item.position.1).powi(2))
                            .sqrt();
                            // Flat plate activation radius: 2.0 units
                            if dist_2d <= 2.0 && (pos.2 - item.position.2).abs() <= 1.0 {
                                should_fire = true;
                            }
                        }
                    }
                    MagicTriggerType::LeverSwitch => {
                        if let Some(pos) = player_pos {
                            let dist = ((pos.0 - item.position.0).powi(2)
                                + (pos.1 - item.position.1).powi(2)
                                + (pos.2 - item.position.2).powi(2))
                            .sqrt();
                            if dist <= self.config.interact_proximity_threshold && debounce_ready {
                                should_fire = true;
                                events.push(InputEvent::KeyDown {
                                    key_code: self.config.interact_key_code,
                                });
                                events.push(InputEvent::KeyUp {
                                    key_code: self.config.interact_key_code,
                                });
                            }
                        }
                    }
                    MagicTriggerType::TimerBox { period_ms, repeat } => {
                        if !item.is_active || *repeat {
                            if now_ms - item.last_trigger_time_ms >= *period_ms {
                                should_fire = true;
                            }
                        }
                    }
                }

                if should_fire
                    && (debounce_ready || matches!(trigger, MagicTriggerType::TimerBox { .. }))
                {
                    item.is_active = true;
                    item.last_trigger_time_ms = now_ms;
                    self.last_action_time_ms = now_ms;
                    self.stats.total_triggers_actuated += 1;
                    self.stats.total_magic_actions_fired += item.actions.len() as u32;
                    triggered_actions.extend(item.actions.clone());
                }
            }
        }

        CastleMagicStepReceipt {
            phase: self.phase,
            events,
            triggered_actions,
            crown_blocked: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    fn setup_supervisor() -> DispatchSupervisor {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        sup
    }

    #[test]
    fn test_proximity_trigger_evaluation_and_action_dispatch() {
        let mut orchestrator = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
        orchestrator.start();
        let supervisor = setup_supervisor();

        // 1. Add item with proximity detector (5.0 units)
        let item = MagicItemEntity::new(
            1,
            "Secret Garden Door",
            (10.0, 10.0, 0.0),
            Some(MagicTriggerType::ProximityDetector {
                detection_radius: 5.0,
            }),
        )
        .with_action(MagicActionKind::SetVisibility { visible: false });
        orchestrator.add_magic_item(item);

        // 2. Far away: no trigger
        let far_pos = Some((50.0, 50.0, 0.0));
        let r1 = orchestrator.step(100.0, far_pos, None, &supervisor, true);
        assert_eq!(r1.triggered_actions.len(), 0);
        assert_eq!(orchestrator.stats().total_triggers_actuated, 0);

        // 3. Step inside radius (12.0, 10.0, 0.0) -> distance = 2.0 <= 5.0
        let close_pos = Some((12.0, 10.0, 0.0));
        let r2 = orchestrator.step(600.0, close_pos, None, &supervisor, true);
        assert_eq!(r2.triggered_actions.len(), 1);
        assert_eq!(
            r2.triggered_actions[0],
            MagicActionKind::SetVisibility { visible: false }
        );
        assert_eq!(orchestrator.stats().total_triggers_actuated, 1);
        assert_eq!(orchestrator.stats().total_magic_actions_fired, 1);
    }

    #[test]
    fn test_tapestry_fast_travel_lifecycle_and_zone_transition() {
        let mut orchestrator = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
        orchestrator.start();
        let supervisor = setup_supervisor();

        // 1. Add Tapestry to Pigswick Academy
        let tapestry = TapestryTeleport::new(
            100,
            "Tapestry to Pigswick Academy",
            "Pigswick Academy",
            "Wysteria",
            (5.0, 0.0, 1.0),
        );
        orchestrator.add_tapestry(tapestry);

        // 2. Start tapestry travel
        assert!(orchestrator.start_tapestry_teleport(100, 100.0).is_ok());
        assert_eq!(orchestrator.phase(), CastleMagicPhase::ActuatingTrigger);

        // 3. Step: Should emit 'X' interact key to activate tapestry
        let r1 = orchestrator.step(150.0, None, None, &supervisor, true);
        assert!(r1.events.contains(&InputEvent::KeyDown { key_code: 0x58 }));
        assert_eq!(
            orchestrator.phase(),
            CastleMagicPhase::AwaitingEstateZoneTransition
        );
        assert_eq!(orchestrator.stats().total_tapestry_teleports, 1);

        // 4. Confirm zone transition arrived at destination
        orchestrator.confirm_zone_transition(EstateZone::CustomEstate("Pigswick Academy".into()));
        assert_eq!(
            orchestrator.current_estate_zone(),
            &EstateZone::CustomEstate("Pigswick Academy".into())
        );
        assert_eq!(orchestrator.phase(), CastleMagicPhase::IdleMonitoring);
        assert_eq!(orchestrator.stats().total_estate_transitions, 1);
    }

    #[test]
    fn test_crown_magic_purchase_hard_exclusion() {
        let mut orchestrator = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
        orchestrator.start();
        let supervisor = setup_supervisor();

        let prompt = "Buy Castle Magic Treasure Card Pack for 250 Crowns";
        let r = orchestrator.step(100.0, None, Some(prompt), &supervisor, true);

        assert!(r.crown_blocked);
        assert_eq!(r.phase, CastleMagicPhase::CrownBlockedDismissed);
        assert_eq!(orchestrator.stats().total_crown_purchases_blocked, 1);
        assert!(r.events.contains(&InputEvent::KeyDown { key_code: 0x1B })); // VK_ESCAPE
    }

    #[test]
    fn test_timer_box_signal_generation() {
        let mut orchestrator = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
        orchestrator.start();
        let supervisor = setup_supervisor();

        // 1. Add timer box configured for 1000ms period
        let timer_item = MagicItemEntity::new(
            2,
            "Garden Fountain Pulsar",
            (0.0, 0.0, 0.0),
            Some(MagicTriggerType::TimerBox {
                period_ms: 1000.0,
                repeat: true,
            }),
        )
        .with_action(MagicActionKind::RotateTo { yaw_rad: 1.57 });
        orchestrator.add_magic_item(timer_item);

        // 2. Step at 500ms: not fired yet
        let r1 = orchestrator.step(500.0, None, None, &supervisor, true);
        assert_eq!(r1.triggered_actions.len(), 0);

        // 3. Step at 1100ms: should fire RotateTo action
        let r2 = orchestrator.step(1100.0, None, None, &supervisor, true);
        assert_eq!(r2.triggered_actions.len(), 1);
        assert_eq!(
            r2.triggered_actions[0],
            MagicActionKind::RotateTo { yaw_rad: 1.57 }
        );
    }

    #[test]
    fn test_supervisory_pause_releases_held_inputs() {
        let mut orchestrator = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
        orchestrator.start();
        let mut supervisor = setup_supervisor();
        supervisor.stop(0.0);

        let r = orchestrator.step(100.0, None, None, &supervisor, false);
        assert!(r.events.contains(&InputEvent::KeyUp { key_code: 0x58 }));
        assert_eq!(r.triggered_actions.len(), 0);
    }
}
