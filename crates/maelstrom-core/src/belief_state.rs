#![forbid(unsafe_code)]
//! `belief_state`: EnKF-style Belief State (`PROP-BELIEF-01`), Soft Sensors,
//! typed spatial reference frames (`ScreenPx` → `WorldFrame`), `PhysicsConstants`,
//! and non-linear drive utility arbitration (`PROP-PHYSICS-01`).

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.belief.state",
        inputs: &["sensor-readings"],
        outputs: &["belief-estimate"],
        subscribes: &[crate::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use serde::{Deserialize, Serialize};

/// Typed spatial reference frames preventing accidental coordinate mixing at compile time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenPx {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClientLogicalPx {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRoi {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BodyFrame {
    pub forward: f64,
    pub lateral: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorldFrame {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl ClientLogicalPx {
    pub fn to_normalized_roi_point(self, client_w: f64, client_h: f64) -> Option<(f64, f64)> {
        if client_w <= 0.0 || client_h <= 0.0 {
            return None;
        }
        Some((
            (self.x / client_w).clamp(0.0, 1.0),
            (self.y / client_h).clamp(0.0, 1.0),
        ))
    }
}

/// Hard per-workspace physical invariants (`PROP-PHYSICS-01`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhysicsConstants {
    /// Measured p99 capture-to-input causal horizon (ms).
    pub p99_latency_ms: f64,
    /// Minimum resolvable mouse delta (spatial quantum).
    pub px_per_deg: f64,
    /// Terminal angular velocity clamp (deg/s).
    pub max_angular_vel_deg_s: f64,
}

impl Default for PhysicsConstants {
    fn default() -> Self {
        Self {
            p99_latency_ms: 40.0,
            px_per_deg: 6.5,
            max_angular_vel_deg_s: 360.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UncertaintyAction {
    Nominal,
    ProbeEpistemic,
    SlowAndRecover,
    EscalateVlm,
}

/// Lightweight 1D/pose EnKF-style Belief State (`estimate + variance`) with Soft Sensor fusion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BeliefState {
    pub estimate: f64,
    pub variance: f64,
    pub probe_variance_threshold: f64,
    pub escalate_variance_threshold: f64,
}

impl Default for BeliefState {
    fn default() -> Self {
        Self {
            estimate: 0.0,
            variance: 0.1,
            probe_variance_threshold: 0.5,
            escalate_variance_threshold: 1.5,
        }
    }
}

impl BeliefState {
    /// Dead-reckoning step increases state variance over time.
    pub fn predict_step(&mut self, delta_est: f64, process_noise: f64) {
        self.estimate += delta_est;
        self.variance += process_noise.max(0.0);
    }

    /// Kalman-style scalar update collapses variance when a clean observation arrives.
    pub fn assimilate_observation(&mut self, observed: f64, sensor_variance: f64) {
        let r = sensor_variance.max(1e-4);
        let gain = self.variance / (self.variance + r);
        self.estimate += gain * (observed - self.estimate);
        self.variance *= 1.0 - gain;
    }

    pub fn uncertainty_action(&self) -> UncertaintyAction {
        if self.variance >= self.escalate_variance_threshold {
            UncertaintyAction::EscalateVlm
        } else if self.variance >= self.probe_variance_threshold {
            UncertaintyAction::ProbeEpistemic
        } else {
            UncertaintyAction::Nominal
        }
    }
}

/// Soft Sensor: infers hidden `in_combat` probability from noisy external signals.
pub fn soft_sensor_in_combat(
    hp_drop_rate_per_s: f64,
    audio_aggro_energy: f64,
    flow_jitter: f64,
) -> f64 {
    let score = 0.45 * hp_drop_rate_per_s.clamp(0.0, 1.0)
        + 0.40 * audio_aggro_energy.clamp(0.0, 1.0)
        + 0.15 * flow_jitter.clamp(0.0, 1.0);
    score.clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriveObjective {
    Survival,
    Maintenance,
    Reward,
}

/// Non-linear drive utility arbitration (`Survival` exponential, `Maintenance` sigmoid, `Reward` linear).
pub fn arbitrate_drive(
    health_ratio: f64,
    stamina_or_mana: f64,
    loot_opportunity: f64,
) -> DriveObjective {
    let deficit = (1.0 - health_ratio.clamp(0.0, 1.0)).max(0.0);
    let survival_u = deficit * deficit * 4.0;
    let maint_u = (1.0 - stamina_or_mana.clamp(0.0, 1.0)) * 1.1;
    let reward_u = loot_opportunity.clamp(0.0, 1.0);

    if survival_u >= maint_u && survival_u >= reward_u && deficit > 0.35 {
        DriveObjective::Survival
    } else if maint_u >= reward_u && stamina_or_mana < 0.30 {
        DriveObjective::Maintenance
    } else {
        DriveObjective::Reward
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn belief_state_grows_on_dead_reckoning_and_collapses_on_observation() {
        let mut belief = BeliefState::default();
        belief.predict_step(1.0, 0.8);
        assert_eq!(
            belief.uncertainty_action(),
            UncertaintyAction::ProbeEpistemic
        );
        belief.predict_step(0.0, 0.9);
        assert_eq!(belief.uncertainty_action(), UncertaintyAction::EscalateVlm);
        belief.assimilate_observation(1.1, 0.05);
        assert_eq!(belief.uncertainty_action(), UncertaintyAction::Nominal);
    }

    #[test]
    fn non_linear_drive_arbitration_prioritizes_survival_near_low_hp() {
        assert_eq!(arbitrate_drive(0.20, 0.80, 0.95), DriveObjective::Survival);
        assert_eq!(
            arbitrate_drive(0.90, 0.15, 0.40),
            DriveObjective::Maintenance
        );
        assert_eq!(arbitrate_drive(0.90, 0.85, 0.70), DriveObjective::Reward);
        assert!(soft_sensor_in_combat(0.8, 0.7, 0.2) > 0.6);
    }
}
