#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `look_servo`: latency-compensated, critically damped camera look for relative-mouse games.
//!
//! The problem it solves: a look loop measures the aim error on a frame that is already old
//! (capture latency) and its own mouse moves take effect later still (actuation latency).
//! Sending the whole measured error as one move every tick (what
//! `leaf_executor::steering_error_to_relative_look_dx` does) re-corrects for moves already sent
//! but not yet visible, so the camera overshoots and hunts. This servo removes that:
//!
//! 1. **Unseen-move compensation (Smith predictor).** Every move it sends is remembered with its
//!    send time. A frame captured at `t` shows only moves sent before `t - actuation_latency`;
//!    the rest are subtracted from the measured error, so nothing is corrected twice.
//! 2. **Lead.** With the target's bearing rate (from a tracker such as
//!    `maelstrom-reflex::target_tracker`), the error is projected from capture time to the
//!    moment the move will land: `error + rate * (now - capture + actuation_latency)`.
//! 3. **Critically damped tracking.** The look rate follows
//!    `a = w^2 * error + 2w * (target_rate - rate)`, bounded by a rate and acceleration limit.
//!    A target that jumps mid-turn bends the existing motion instead of restarting it, a
//!    step does not overshoot, and a lost or stale target decays the look rate smoothly to
//!    zero (neutral decay) instead of continuing to spin.
//! 4. **Sub-count carry.** Fractions of a mouse count carry to the next tick, so a small
//!    error still converges instead of rounding to zero forever.
//!
//! Arithmetic only: it reads no frame, holds no lease and sends nothing. The caller sends the
//! returned counts through the guarded actuator and calls [`LookServo::cancel_last`] if that
//! dispatch was refused, so the unseen-move ledger stays truthful. Game-neutral: degrees and
//! counts per degree come from the caller's calibration.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.act.look-servo",
        inputs: &["aim-error", "target-rate", "look-calibration"],
        outputs: &["relative-look-counts"],
        subscribes: &[DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

/// Moves remembered for unseen-move compensation. At a 500 Hz tick this covers two seconds,
/// longer than any frame the servo will accept ([`LookServoConfig::max_sample_age_ms`]).
const MAX_IN_FLIGHT: usize = 1024;
/// Smallest and largest tick step the integrator accepts. Below 1 ms the clock is not
/// advancing usefully; above 100 ms the host stalled, and integrating a whole stall at once
/// would fling the camera, so the step is clamped.
const MIN_DT_S: f64 = 0.001;
const MAX_DT_S: f64 = 0.1;

/// Tuning for one axis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LookServoConfig {
    /// Natural frequency `w` in rad/s. 8 settles a step in about 0.6 s (`~5/w`) and keeps
    /// `w * dt` well under 0.5 at a 60 Hz tick, where the discrete integrator stays stable.
    pub omega: f64,
    /// Largest look rate, degrees per second. 360 is a brisk human flick.
    pub max_rate_deg_s: f64,
    /// Largest look acceleration, degrees per second squared.
    pub max_accel_deg_s2: f64,
    /// Time from sending a move to its effect being capturable, ms. Per game and machine;
    /// measure it (Calibrate) rather than trust the default.
    pub actuation_latency_ms: f64,
    /// A sample captured longer ago than this is treated as no sample (target lost).
    pub max_sample_age_ms: u64,
}

impl Default for LookServoConfig {
    fn default() -> Self {
        Self {
            omega: 8.0,
            max_rate_deg_s: 360.0,
            max_accel_deg_s2: 3_600.0,
            actuation_latency_ms: 30.0,
            max_sample_age_ms: 500,
        }
    }
}

/// One aim measurement for one axis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AimSample {
    /// When the frame it was measured on was captured (host clock, ms).
    pub captured_at_ms: u64,
    /// Aim error at capture, degrees. Positive: the target is left of (yaw) or above (pitch)
    /// the crosshair, the same sign as `steering_error_to_relative_look_dx`.
    pub error_deg: f64,
    /// The target's bearing rate, degrees per second, same sign. 0 when unknown.
    pub target_rate_deg_s: f64,
}

/// What one tick decided.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LookStep {
    /// Mouse counts to send this tick (negative: left/up, the usual pointer-lock convention).
    pub counts: i32,
    /// The error the servo acted on after unseen-move and lead compensation, degrees.
    /// `None` when there was no usable sample and the look rate was decaying.
    pub predicted_error_deg: Option<f64>,
    /// Look rate after this tick, degrees per second.
    pub rate_deg_s: f64,
}

/// One axis of the servo. Use two for yaw and pitch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookServo {
    config: LookServoConfig,
    rate_deg_s: f64,
    carry_counts: f64,
    last_ms: Option<u64>,
    /// `(sent_at_ms, degrees turned)`, oldest first.
    in_flight: VecDeque<(u64, f64)>,
}

impl LookServo {
    /// A servo at rest. Fails on a non-finite or non-positive tuning value.
    pub fn new(config: LookServoConfig) -> Result<Self, String> {
        for (name, v) in [
            ("omega", config.omega),
            ("max_rate_deg_s", config.max_rate_deg_s),
            ("max_accel_deg_s2", config.max_accel_deg_s2),
        ] {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("invalid {name}: {v}"));
            }
        }
        if !(config.actuation_latency_ms.is_finite() && config.actuation_latency_ms >= 0.0) {
            return Err(format!(
                "invalid actuation_latency_ms: {}",
                config.actuation_latency_ms
            ));
        }
        Ok(Self {
            config,
            rate_deg_s: 0.0,
            carry_counts: 0.0,
            last_ms: None,
            in_flight: VecDeque::new(),
        })
    }

    /// Current look rate, degrees per second.
    #[must_use]
    pub fn rate_deg_s(&self) -> f64 {
        self.rate_deg_s
    }

    /// Stops at once and forgets every remembered move: after a takeover, hard stop, lease
    /// loss or target switch.
    pub fn reset(&mut self) {
        self.rate_deg_s = 0.0;
        self.carry_counts = 0.0;
        self.in_flight.clear();
    }

    /// The last step's move was not sent (dispatch refused): forget it and stop, so the
    /// unseen-move ledger does not subtract a turn that never happened.
    pub fn cancel_last(&mut self) {
        self.in_flight.pop_back();
        self.rate_deg_s = 0.0;
        self.carry_counts = 0.0;
    }

    /// Degrees sent but not yet visible in a frame captured at `captured_at_ms`.
    fn unseen_deg(&self, captured_at_ms: u64) -> f64 {
        let latency = self.config.actuation_latency_ms;
        self.in_flight
            .iter()
            .filter(|(sent, _)| *sent as f64 + latency > captured_at_ms as f64)
            .map(|(_, deg)| deg)
            .sum()
    }

    /// One tick at `now_ms`. `sample` is the latest aim measurement, if any; `counts_per_deg`
    /// is the calibrated mouse counts per degree; `max_step_counts` bounds one tick's move.
    pub fn step(
        &mut self,
        now_ms: u64,
        sample: Option<&AimSample>,
        counts_per_deg: f64,
        max_step_counts: i32,
    ) -> Result<LookStep, String> {
        if !(counts_per_deg.is_finite() && counts_per_deg > 0.0) {
            return Err(format!("invalid counts_per_deg: {counts_per_deg}"));
        }
        if max_step_counts <= 0 {
            return Err(format!("invalid max_step_counts: {max_step_counts}"));
        }
        let dt = match self.last_ms {
            Some(last) => (now_ms.saturating_sub(last) as f64 / 1_000.0).clamp(MIN_DT_S, MAX_DT_S),
            // First tick: assume a 60 Hz step rather than integrate from an unknown past.
            None => 1.0 / 60.0,
        };
        self.last_ms = Some(now_ms);
        let usable = sample.filter(|s| {
            s.error_deg.is_finite()
                && s.target_rate_deg_s.is_finite()
                && s.captured_at_ms <= now_ms
                && now_ms - s.captured_at_ms <= self.config.max_sample_age_ms
        });
        let w = self.config.omega;
        let (accel, predicted) = match usable {
            Some(s) => {
                let lead_s = (now_ms - s.captured_at_ms) as f64 / 1_000.0
                    + self.config.actuation_latency_ms / 1_000.0;
                let error =
                    s.error_deg - self.unseen_deg(s.captured_at_ms) + s.target_rate_deg_s * lead_s;
                (
                    w * w * error + 2.0 * w * (s.target_rate_deg_s - self.rate_deg_s),
                    Some(error),
                )
            }
            // No target: critically damped decay of the look rate toward zero.
            None => (-2.0 * w * self.rate_deg_s, None),
        };
        let accel = accel.clamp(-self.config.max_accel_deg_s2, self.config.max_accel_deg_s2);
        self.rate_deg_s = (self.rate_deg_s + accel * dt)
            .clamp(-self.config.max_rate_deg_s, self.config.max_rate_deg_s);

        // Positive degrees turn left/up, which is negative mouse counts.
        let wanted = -self.rate_deg_s * dt * counts_per_deg + self.carry_counts;
        let limit = f64::from(max_step_counts);
        let counts = wanted.round().clamp(-limit, limit);
        self.carry_counts = if counts.abs() >= limit {
            // Clamped: drop the carry rather than bank a backlog that would fire later.
            0.0
        } else {
            wanted - counts
        };
        // `counts` is integral and within `max_step_counts`, which is an i32.
        let counts = counts as i32;
        if counts != 0 {
            if self.in_flight.len() >= MAX_IN_FLIGHT {
                self.in_flight.pop_front();
            }
            self.in_flight
                .push_back((now_ms, -f64::from(counts) / counts_per_deg));
        }
        // Forget moves every acceptable frame already shows.
        let horizon = self.config.max_sample_age_ms as f64 + self.config.actuation_latency_ms;
        while self
            .in_flight
            .front()
            .is_some_and(|(sent, _)| (*sent as f64) + horizon < now_ms as f64)
        {
            self.in_flight.pop_front();
        }
        if usable.is_none() && self.rate_deg_s.abs() < 1e-3 {
            self.rate_deg_s = 0.0;
            self.carry_counts = 0.0;
        }
        Ok(LookStep {
            counts,
            predicted_error_deg: predicted,
            rate_deg_s: self.rate_deg_s,
        })
    }
}
