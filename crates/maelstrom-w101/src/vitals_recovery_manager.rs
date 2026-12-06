//! `vitals_recovery_manager`: Autonomous health and mana replenishment supervisor.
//!
//! Manages the two-tier vitals recovery lifecycle:
//! 1. Tier 1 (Immediate Potion Pulse): If character vitals (health or mana) drop below safe
//!    thresholds and filled potion bottles are available, dispatches a potion consumption event
//!    and tracks debounce timing.
//! 2. Tier 2 (Topological Refill Trip): If potions are exhausted (0 available), captures the current
//!    quest route, synthesizes an emergency diversion route to the Commons Potion Vendor / Fountain,
//!    executes the refill interaction upon arrival, restores potion inventory, and automatically resumes
//!    the interrupted quest.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.vitals.recover",
        inputs: &["health", "mana", "potion-count"],
        outputs: &["recovery-action"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::steering::Pose2D;
use maelstrom_core::InputEvent;

use crate::quest_interpreter::W101QuestFact;
use crate::quest_route_synthesizer::{QuestRoute, QuestRouteSynthesizer};

/// Configuration settings for automated vitals recovery and potion replenishment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VitalsRecoveryConfig {
    /// Health ratio threshold below which recovery activates (default: 0.25).
    pub min_safe_health_ratio: f64,
    /// Mana ratio threshold below which recovery activates (default: 0.10).
    pub min_safe_mana_ratio: f64,
    /// Maximum number of filled potion bottles the character can hold (default: 2).
    pub max_potions: u32,
    /// Virtual key code emitted to consume a potion bottle (default: 0x48 = 'H' or heal/potion shortcut).
    pub potion_key_code: u32,
    /// Normalized coordinates of the health globe potion bottle click target.
    pub potion_click_normalized: (f64, f64),
    /// Minimum time in milliseconds between successive potion consumption attempts (default: 1200.0).
    pub potion_cooldown_ms: f64,
    /// Distance threshold from Potion Vendor to consider arrival complete (default: 45.0).
    pub vendor_arrival_tolerance: f64,
}

impl Default for VitalsRecoveryConfig {
    fn default() -> Self {
        Self {
            min_safe_health_ratio: 0.25,
            min_safe_mana_ratio: 0.10,
            max_potions: 2,
            potion_key_code: 0x48, // 'H' key
            potion_click_normalized: (0.245, 0.945),
            potion_cooldown_ms: 1200.0,
            vendor_arrival_tolerance: 45.0,
        }
    }
}

/// Operational state of the vitals recovery state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RecoveryState {
    /// Character is in good health and mana; normal autonomous gameplay.
    Healthy,
    /// Consumed a potion; waiting for vitals globe replenishment animation/observation.
    DrinkingPotion { start_time_ms: f64 },
    /// Potions are exhausted (0 available); traveling to Commons Potion Vendor/Fountain.
    DivertingToRefill {
        previous_route: Option<QuestRoute>,
        refill_route: QuestRoute,
    },
    /// Arrived at Potion Vendor/Fountain; executing interact pulse to purchase refill.
    InteractingWithRefill {
        start_time_ms: f64,
        previous_route: Option<QuestRoute>,
    },
    /// Refill complete; resuming the interrupted quest route.
    ResumingQuest { restored_route: QuestRoute },
}

/// Action output emitted on each recovery management cycle.
#[derive(Debug, Clone, PartialEq)]
pub enum RecoveryCycleAction {
    /// No recovery action required; character is healthy or actively traversing to vendor.
    None,
    /// Emit potion consumption input event(s).
    DrinkPotion {
        events: Vec<InputEvent>,
        remaining_potions: u32,
    },
    /// Divert navigation to Commons Potion Vendor.
    DivertToRefill { refill_route: QuestRoute },
    /// Execute interaction with Potion Vendor.
    ExecuteRefill { events: Vec<InputEvent> },
    /// Resume the interrupted quest navigation route.
    ResumeQuest { restored_route: QuestRoute },
}

/// Autonomous vitals supervisor managing in-combat/open-world potion usage and vendor refills.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VitalsRecoveryManager {
    config: VitalsRecoveryConfig,
    state: RecoveryState,
    available_potions: u32,
    last_potion_time_ms: f64,
    refills_completed: u32,
    potions_drunk: u32,
}

impl Default for VitalsRecoveryManager {
    fn default() -> Self {
        Self::new(VitalsRecoveryConfig::default())
    }
}

impl VitalsRecoveryManager {
    /// Creates a new `VitalsRecoveryManager` with filled potion bottles.
    pub fn new(config: VitalsRecoveryConfig) -> Self {
        let max_potions = config.max_potions;
        Self {
            config,
            state: RecoveryState::Healthy,
            available_potions: max_potions,
            last_potion_time_ms: 0.0,
            refills_completed: 0,
            potions_drunk: 0,
        }
    }

    #[inline]
    pub fn config(&self) -> &VitalsRecoveryConfig {
        &self.config
    }

    #[inline]
    pub fn state(&self) -> &RecoveryState {
        &self.state
    }

    #[inline]
    pub fn is_recovering(&self) -> bool {
        self.state != RecoveryState::Healthy
    }

    #[inline]
    pub fn available_potions(&self) -> u32 {
        self.available_potions
    }

    #[inline]
    pub fn set_available_potions(&mut self, count: u32) {
        self.available_potions = count.min(self.config.max_potions);
    }

    #[inline]
    pub fn max_potions(&self) -> u32 {
        self.config.max_potions
    }

    #[inline]
    pub fn refills_completed(&self) -> u32 {
        self.refills_completed
    }

    #[inline]
    pub fn potions_drunk(&self) -> u32 {
        self.potions_drunk
    }

    /// Fully restores potion bottles to maximum capacity.
    pub fn refill_potions(&mut self) {
        self.available_potions = self.config.max_potions;
        self.refills_completed += 1;
    }

    /// Evaluates vitals and steps the recovery state machine.
    pub fn step(
        &mut self,
        now_ms: f64,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        current_zone: &str,
        current_pose: Option<&Pose2D>,
        active_route: Option<&QuestRoute>,
        route_synthesizer: &QuestRouteSynthesizer,
    ) -> RecoveryCycleAction {
        let health_safe = health_ratio.map_or(true, |h| h >= self.config.min_safe_health_ratio);
        let mana_safe = mana_ratio.map_or(true, |m| m >= self.config.min_safe_mana_ratio);
        let vitals_safe = health_safe && mana_safe;

        let current_state = self.state.clone();

        // 1. If vitals are currently safe
        if vitals_safe {
            match current_state {
                RecoveryState::DrinkingPotion { start_time_ms } => {
                    if now_ms - start_time_ms >= self.config.potion_cooldown_ms {
                        self.state = RecoveryState::Healthy;
                    }
                    return RecoveryCycleAction::None;
                }
                RecoveryState::InteractingWithRefill { previous_route, .. } => {
                    self.state = RecoveryState::Healthy;
                    if let Some(prev) = previous_route {
                        return RecoveryCycleAction::ResumeQuest {
                            restored_route: prev,
                        };
                    } else {
                        return RecoveryCycleAction::None;
                    }
                }
                RecoveryState::ResumingQuest { .. } => {
                    self.state = RecoveryState::Healthy;
                    return RecoveryCycleAction::None;
                }
                RecoveryState::DivertingToRefill { previous_route, .. } => {
                    // Restored in transit (e.g. collected red/blue wisps in street)
                    self.state = RecoveryState::Healthy;
                    if let Some(prev) = previous_route {
                        return RecoveryCycleAction::ResumeQuest {
                            restored_route: prev,
                        };
                    } else {
                        return RecoveryCycleAction::None;
                    }
                }
                RecoveryState::Healthy => {
                    return RecoveryCycleAction::None;
                }
            }
        }

        // 2. Vitals are below safe threshold (!vitals_safe)
        match current_state {
            RecoveryState::DrinkingPotion { start_time_ms } => {
                let elapsed = now_ms - start_time_ms;
                if elapsed < self.config.potion_cooldown_ms {
                    // Still waiting for potion drink debounce
                    RecoveryCycleAction::None
                } else if self.available_potions > 0 {
                    // Still low on vitals; consume next potion
                    self.consume_potion(now_ms)
                } else {
                    // Potions exhausted after drinking; divert to vendor
                    self.divert_to_vendor(
                        now_ms,
                        current_zone,
                        current_pose,
                        active_route,
                        route_synthesizer,
                    )
                }
            }
            RecoveryState::DivertingToRefill {
                previous_route,
                refill_route,
            } => {
                // Check if character has reached Potion Vendor arrival tolerance
                let (target_x, target_y, _) = refill_route.target_coordinates;
                let reached_vendor = current_pose.map_or(false, |pose| {
                    let dx = pose.x - target_x;
                    let dy = pose.y - target_y;
                    (dx * dx + dy * dy).sqrt() <= self.config.vendor_arrival_tolerance
                });

                if reached_vendor {
                    self.state = RecoveryState::InteractingWithRefill {
                        start_time_ms: now_ms,
                        previous_route: previous_route.clone(),
                    };
                    self.refill_potions();

                    // Emit 'X' interact key pulse
                    let events = vec![
                        InputEvent::KeyDown { key_code: 0x58 }, // 'X' key
                        InputEvent::Sleep { duration_ms: 100 },
                        InputEvent::KeyUp { key_code: 0x58 },
                    ];
                    RecoveryCycleAction::ExecuteRefill { events }
                } else {
                    RecoveryCycleAction::None
                }
            }
            RecoveryState::InteractingWithRefill { previous_route, .. } => {
                // Waiting for refill dialogue / interaction to settle
                if let Some(prev) = previous_route {
                    self.state = RecoveryState::ResumingQuest {
                        restored_route: prev.clone(),
                    };
                    RecoveryCycleAction::ResumeQuest {
                        restored_route: prev,
                    }
                } else {
                    self.state = RecoveryState::Healthy;
                    RecoveryCycleAction::None
                }
            }
            RecoveryState::Healthy | RecoveryState::ResumingQuest { .. } => {
                if self.available_potions > 0 {
                    self.consume_potion(now_ms)
                } else {
                    self.divert_to_vendor(
                        now_ms,
                        current_zone,
                        current_pose,
                        active_route,
                        route_synthesizer,
                    )
                }
            }
        }
    }

    fn consume_potion(&mut self, now_ms: f64) -> RecoveryCycleAction {
        self.available_potions = self.available_potions.saturating_sub(1);
        self.potions_drunk += 1;
        self.last_potion_time_ms = now_ms;
        self.state = RecoveryState::DrinkingPotion {
            start_time_ms: now_ms,
        };

        let events = vec![
            InputEvent::KeyDown {
                key_code: self.config.potion_key_code,
            },
            InputEvent::Sleep { duration_ms: 80 },
            InputEvent::KeyUp {
                key_code: self.config.potion_key_code,
            },
        ];

        RecoveryCycleAction::DrinkPotion {
            events,
            remaining_potions: self.available_potions,
        }
    }

    fn divert_to_vendor(
        &mut self,
        _now_ms: f64,
        current_zone: &str,
        current_pose: Option<&Pose2D>,
        active_route: Option<&QuestRoute>,
        route_synthesizer: &QuestRouteSynthesizer,
    ) -> RecoveryCycleAction {
        let Some(refill_fact) = W101QuestFact::parse_from_text(
            "Vitals Refill",
            "Talk to Commons Potion Vendor in Commons",
            false,
            None,
        ) else {
            return RecoveryCycleAction::None;
        };

        if let Ok(refill_route) =
            route_synthesizer.plan_route(&refill_fact, current_zone, current_pose)
        {
            self.state = RecoveryState::DivertingToRefill {
                previous_route: active_route.cloned(),
                refill_route: refill_route.clone(),
            };
            RecoveryCycleAction::DivertToRefill { refill_route }
        } else {
            RecoveryCycleAction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest_domain::ZONE_COMMONS;

    #[test]
    fn test_vitals_recovery_healthy_requires_no_action() {
        let mut mgr = VitalsRecoveryManager::default();
        let synth = QuestRouteSynthesizer::new();

        let action = mgr.step(
            100.0,
            Some(1.0),
            Some(1.0),
            ZONE_COMMONS,
            None,
            None,
            &synth,
        );

        assert_eq!(action, RecoveryCycleAction::None);
        assert!(!mgr.is_recovering());
        assert_eq!(mgr.available_potions(), 2);
    }

    #[test]
    fn test_vitals_recovery_drinks_potion_when_low_health() {
        let mut mgr = VitalsRecoveryManager::default();
        let synth = QuestRouteSynthesizer::new();

        // Health drops to 15% (below 25% threshold)
        let action = mgr.step(
            100.0,
            Some(0.15),
            Some(1.0),
            ZONE_COMMONS,
            None,
            None,
            &synth,
        );

        match action {
            RecoveryCycleAction::DrinkPotion {
                events,
                remaining_potions,
            } => {
                assert_eq!(remaining_potions, 1);
                assert_eq!(events.len(), 3);
            }
            _ => panic!("Expected DrinkPotion action"),
        }

        assert!(mgr.is_recovering());
        assert_eq!(mgr.potions_drunk(), 1);

        // Subsequent step before cooldown waiting for potion effect
        let action2 = mgr.step(
            200.0,
            Some(0.15),
            Some(1.0),
            ZONE_COMMONS,
            None,
            None,
            &synth,
        );
        assert_eq!(action2, RecoveryCycleAction::None);

        // Vitals replenish back to 100% -> returns to Healthy
        let action3 = mgr.step(
            1500.0,
            Some(1.0),
            Some(1.0),
            ZONE_COMMONS,
            None,
            None,
            &synth,
        );
        assert_eq!(action3, RecoveryCycleAction::None);
        assert!(!mgr.is_recovering());
        assert_eq!(mgr.available_potions(), 1);
    }

    #[test]
    fn test_vitals_recovery_diverts_to_vendor_when_potions_exhausted() {
        let mut mgr = VitalsRecoveryManager::default();
        mgr.set_available_potions(0); // 0 potions available
        let synth = QuestRouteSynthesizer::new();

        // Low health in Ravenwood
        let action = mgr.step(
            100.0,
            Some(0.15),
            Some(1.0),
            "WizardCity_Ravenwood",
            None,
            None,
            &synth,
        );

        let refill_route = match action {
            RecoveryCycleAction::DivertToRefill { refill_route } => refill_route,
            _ => panic!("Expected DivertToRefill action"),
        };

        assert_eq!(refill_route.destination_zone, "WizardCity_Commons");
        assert_eq!(refill_route.target_anchor_name, "Commons Potion Vendor");
        assert!(mgr.is_recovering());

        // Arrives at vendor in Commons (x: 120.0, y: -80.0)
        let vendor_pose = Pose2D::new(125.0, -82.0, 0.0);
        let action2 = mgr.step(
            500.0,
            Some(0.15),
            Some(1.0),
            "WizardCity_Commons",
            Some(&vendor_pose),
            None,
            &synth,
        );

        match action2 {
            RecoveryCycleAction::ExecuteRefill { events } => {
                assert_eq!(events.len(), 3);
            }
            _ => panic!("Expected ExecuteRefill action"),
        }

        assert_eq!(mgr.available_potions(), 2); // Refilled to max!
        assert_eq!(mgr.refills_completed(), 1);
    }
}
