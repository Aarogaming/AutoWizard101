#![forbid(unsafe_code)]
//! `signal_cv`: Normalized `[0.0, 1.0]` Control Voltage (`CV`) signal primitives,
//! deadband hysteresis, allostasis ($\Delta / \Delta t$) rate triggers, and Eurorack-style
//! `Gate` DSP blocks (`SlewLimiter`, `Differentiator`, `Comparator`, `SampleAndHold`).

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.signal.control-voltage",
        inputs: &["normalized-signal"],
        outputs: &["gate-signals"],
        subscribes: &[crate::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use serde::{Deserialize, Serialize};

/// hot_path
///
/// Clamps any scalar reading into the normalized `[0.0, 1.0]` CV range.
#[inline]
pub fn clamp_cv(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    value.clamp(0.0, 1.0)
}

/// Configuration for a `[0.0, 1.0]` deadband hysteresis + allostasis monitor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HysteresisConfig {
    /// Fires active when `value <= trigger_below` for `dwell_ms`.
    pub trigger_below: f64,
    /// Resets inactive when `value >= reset_above` for `dwell_ms`.
    pub reset_above: f64,
    /// Minimum sustained dwell before flipping state.
    pub dwell_ms: f64,
    /// Optional allostasis rate trigger: if `dv/dt <= -allostasis_drop_per_sec`
    /// while `value <= allostasis_ceiling`, fires early before hitting `trigger_below`.
    pub allostasis_drop_per_sec: Option<f64>,
    pub allostasis_ceiling: f64,
}

impl Default for HysteresisConfig {
    fn default() -> Self {
        Self {
            trigger_below: 0.30,
            reset_above: 0.55,
            dwell_ms: 150.0,
            allostasis_drop_per_sec: Some(0.25),
            allostasis_ceiling: 0.70,
        }
    }
}

/// Stateful hysteresis + allostasis monitor for `MeterROI` facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HysteresisMonitor {
    config: HysteresisConfig,
    active: bool,
    pending_ms: f64,
    diff: Differentiator,
}

impl HysteresisMonitor {
    pub fn new(config: HysteresisConfig) -> Self {
        Self {
            config,
            active: false,
            pending_ms: 0.0,
            diff: Differentiator::default(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// hot_path
    ///
    /// Updates with a normalized `[0.0, 1.0]` reading at `timestamp_ms`. Returns current `active` gate.
    pub fn update(&mut self, value: f64, timestamp_ms: f64) -> bool {
        let v = clamp_cv(value);
        let dt_ms = self.diff.last_dt_ms(timestamp_ms);
        let rate = self.diff.update(v, timestamp_ms);

        let allostatic_trip = self
            .config
            .allostasis_drop_per_sec
            .is_some_and(|drop| v <= self.config.allostasis_ceiling && rate <= -drop);

        if !self.active {
            if allostatic_trip {
                self.active = true;
                self.pending_ms = 0.0;
            } else if v <= self.config.trigger_below {
                self.pending_ms += dt_ms;
                if self.pending_ms >= self.config.dwell_ms {
                    self.active = true;
                    self.pending_ms = 0.0;
                }
            } else {
                self.pending_ms = 0.0;
            }
        } else if v >= self.config.reset_above {
            self.pending_ms += dt_ms;
            if self.pending_ms >= self.config.dwell_ms {
                self.active = false;
                self.pending_ms = 0.0;
            }
        } else {
            self.pending_ms = 0.0;
        }
        self.active
    }
}

/// Limits how fast a `CV` signal can change per second (smooths jittery steering/bars).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SlewLimiter {
    pub max_rise_per_sec: f64,
    pub max_fall_per_sec: f64,
    current: Option<f64>,
    last_ts_ms: Option<f64>,
}

impl SlewLimiter {
    pub fn new(max_rise_per_sec: f64, max_fall_per_sec: f64) -> Self {
        Self {
            max_rise_per_sec: max_rise_per_sec.abs(),
            max_fall_per_sec: max_fall_per_sec.abs(),
            current: None,
            last_ts_ms: None,
        }
    }

    /// hot_path
    pub fn step(&mut self, target: f64, timestamp_ms: f64) -> f64 {
        let clamped = clamp_cv(target);
        let Some(prev) = self.current else {
            self.current = Some(clamped);
            self.last_ts_ms = Some(timestamp_ms);
            return clamped;
        };
        let dt_s = ((timestamp_ms - self.last_ts_ms.unwrap_or(timestamp_ms)).max(0.0)) / 1000.0;
        self.last_ts_ms = Some(timestamp_ms);
        let delta = clamped - prev;
        let next = if delta >= 0.0 {
            prev + delta.min(self.max_rise_per_sec * dt_s)
        } else {
            prev - (-delta).min(self.max_fall_per_sec * dt_s)
        };
        self.current = Some(next);
        next
    }
}

/// Computes rate of change (`dv / dt` in units per second).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Differentiator {
    prev_val: Option<f64>,
    prev_ts_ms: Option<f64>,
}

impl Differentiator {
    pub fn last_dt_ms(&self, timestamp_ms: f64) -> f64 {
        self.prev_ts_ms
            .map(|prev| (timestamp_ms - prev).max(0.0))
            .unwrap_or(0.0)
    }

    pub fn update(&mut self, value: f64, timestamp_ms: f64) -> f64 {
        let rate = match (self.prev_val, self.prev_ts_ms) {
            (Some(pv), Some(pt)) if timestamp_ms > pt => {
                (value - pv) / ((timestamp_ms - pt) / 1000.0)
            }
            _ => 0.0,
        };
        self.prev_val = Some(value);
        self.prev_ts_ms = Some(timestamp_ms);
        rate
    }
}

/// Binary `Gate` comparator with optional inversion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Comparator {
    pub threshold: f64,
    pub invert: bool,
}

impl Comparator {
    pub fn eval(&self, cv: f64) -> bool {
        let high = cv >= self.threshold;
        if self.invert {
            !high
        } else {
            high
        }
    }
}

/// Latches a `CV` value whenever `gate` rises from `false` to `true`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SampleAndHold {
    held: f64,
    prev_gate: bool,
}

impl SampleAndHold {
    pub fn step(&mut self, cv: f64, gate: bool) -> f64 {
        if gate && !self.prev_gate {
            self.held = clamp_cv(cv);
        }
        self.prev_gate = gate;
        self.held
    }

    pub fn value(&self) -> f64 {
        self.held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hysteresis_retains_state_inside_deadband_and_trips_early_on_allostasis() {
        let mut mon = HysteresisMonitor::new(HysteresisConfig {
            trigger_below: 0.30,
            reset_above: 0.60,
            dwell_ms: 100.0,
            allostasis_drop_per_sec: Some(0.50),
            allostasis_ceiling: 0.70,
        });
        assert!(!mon.update(0.80, 0.0));
        // Slow drift to 0.40 stays inside deadband -> inactive
        assert!(!mon.update(0.40, 2000.0));
        // Rapid drop from 0.65 -> 0.50 in 100 ms (-1.5 / s) trips allostasis early
        assert!(!mon.update(0.65, 3000.0));
        assert!(mon.update(0.50, 3100.0));
        // Remains active inside deadband [0.30, 0.60]
        assert!(mon.update(0.50, 3200.0));
        // Must sustain >= 0.60 for dwell_ms to reset
        assert!(mon.update(0.65, 3250.0));
        assert!(!mon.update(0.65, 3360.0));
    }

    #[test]
    fn eurorack_slew_and_sample_hold_behave_deterministically() {
        let mut slew = SlewLimiter::new(1.0, 1.0);
        assert_eq!(slew.step(0.0, 0.0), 0.0);
        assert!((slew.step(1.0, 250.0) - 0.25).abs() < 1e-9);

        let mut sh = SampleAndHold::default();
        assert_eq!(sh.step(0.42, false), 0.0);
        assert_eq!(sh.step(0.75, true), 0.75);
        assert_eq!(sh.step(0.10, true), 0.75);
    }
}
