#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `conformal_drift`: GlassBox Split-Conformal Prediction calibration & Page-Hinkley online
//! drift detection (`PROP-SCORE-01`, `PROP-ADAPTER-01`, `PROP-WATCHDOG-01`).
//!
//! # Why This Is Not a Black Box
//! - **Distribution-free Split-Conformal quantile (`SplitConformalCalibrator`):** Computes an
//!   exact finite-sample upper quantile `q_hat` over observed calibration residuals (`|y - y_hat|`)
//!   giving a mathematical `(1 - alpha)` coverage guarantee without neural weights or hidden state.
//! - **Explicit Cumulative-Sum Drift (`PageHinkleyDriftDetector`):** Tracks running mean,
//!   cumulative excess `sum`, and `min_sum` with inspectable `delta` (admissible magnitude) and
//!   `lambda` (trip threshold).
//! - **Fail-Closed Card Downgrade (`evaluate_conformal_drift`):** Emits an explicit
//!   [`CardRecheckVerdict`] (`Stable`, `WarnDrift`, or `DowngradeToNeedsRecheck`) so game-patch
//!   font/DPI/physics shifts automatically downgrade affected `Verified` cards before bad clicks.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.score.drift-detect",
        inputs: &["calibration-scores", "observations"],
        outputs: &["band-verdict", "drift-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Actionable GlassBox verdict emitted when evaluating live residuals against calibration bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardRecheckVerdict {
    /// Residuals stay within conformal coverage and Page-Hinkley shows no sustained drift.
    Stable,
    /// Conformal out-of-band rate is elevated, but Page-Hinkley has not yet crossed `lambda`.
    WarnDrift,
    /// Sustained drift detected; downgrade affected `Verified` cards to `NeedsRecheck`.
    DowngradeToNeedsRecheck,
}

/// Finite-sample Split-Conformal calibrator over non-negative nonconformity scores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitConformalCalibrator {
    /// Target miscoverage level `alpha` in `(0.0, 1.0)` (e.g., `0.05` for 95% coverage).
    pub alpha: f64,
    /// Calibrated conformal threshold `q_hat` (`0.0` when uncalibrated).
    pub q_hat: f64,
    /// Number of finite calibration scores used to compute `q_hat`.
    pub calibration_count: usize,
}

impl SplitConformalCalibrator {
    /// Fits `q_hat` from calibration residuals at significance `alpha` (clamped to `[0.001, 0.5]`).
    ///
    /// Uses the finite-sample conformal index `ceil((n + 1) * (1 - alpha)) / n` so coverage
    /// holds without distributional assumptions.
    #[must_use]
    pub fn fit(residuals: &[f64], alpha: f64) -> Self {
        let clamped_alpha = if alpha.is_finite() {
            alpha.clamp(0.001, 0.5)
        } else {
            0.05
        };
        let mut clean: Vec<f64> = residuals
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .map(f64::abs)
            .collect();
        if clean.is_empty() {
            return Self {
                alpha: clamped_alpha,
                q_hat: 0.0,
                calibration_count: 0,
            };
        }
        clean.sort_by(|a, b| a.total_cmp(b));
        let n = clean.len();
        // Exact finite-sample split-conformal rank: ceil((n + 1) * (1 - alpha)) in 1..=n.
        let target_rank = ((n as f64 + 1.0) * (1.0 - clamped_alpha)).ceil() as usize;
        let idx = target_rank.saturating_sub(1).min(n - 1);
        Self {
            alpha: clamped_alpha,
            q_hat: clean[idx],
            calibration_count: n,
        }
    }

    /// Returns `true` iff `residual.abs() <= self.q_hat` (and finite).
    #[must_use]
    pub fn is_in_band(&self, residual: f64) -> bool {
        residual.is_finite() && self.calibration_count > 0 && residual.abs() <= self.q_hat
    }
}

/// Inspectable Page-Hinkley sequential change-point detector for upward residual drift.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageHinkleyDriftDetector {
    /// Minimum admissible drift magnitude `delta >= 0.0`.
    pub delta: f64,
    /// Cumulative trip threshold `lambda > 0.0`.
    pub lambda: f64,
    /// Number of observations ingested.
    pub observations: usize,
    /// Running mean of absolute residuals.
    pub running_mean: f64,
    /// Current cumulative sum `m_T`.
    pub cumulative_sum: f64,
    /// Historical minimum `M_T = min_{t <= T} m_t`.
    pub min_sum: f64,
    /// Peak Page-Hinkley statistic `max(m_T - M_T)` observed.
    pub peak_statistic: f64,
    /// `true` once `m_T - M_T > lambda`.
    pub drift_detected: bool,
}

impl PageHinkleyDriftDetector {
    /// Creates a new Page-Hinkley detector with explicit `(delta, lambda)` thresholds.
    #[must_use]
    pub fn new(delta: f64, lambda: f64) -> Self {
        Self {
            delta: if delta.is_finite() && delta >= 0.0 {
                delta
            } else {
                0.01
            },
            lambda: if lambda.is_finite() && lambda > 0.0 {
                lambda
            } else {
                0.5
            },
            observations: 0,
            running_mean: 0.0,
            cumulative_sum: 0.0,
            min_sum: 0.0,
            peak_statistic: 0.0,
            drift_detected: false,
        }
    }

    /// Updates the detector with one residual observation; non-finite values are ignored fail-closed.
    pub fn observe(&mut self, residual: f64) -> bool {
        if !residual.is_finite() {
            return self.drift_detected;
        }
        let x = residual.abs();
        self.observations += 1;
        let n = self.observations as f64;
        self.running_mean += (x - self.running_mean) / n;
        self.cumulative_sum += x - self.running_mean - self.delta;
        if self.cumulative_sum < self.min_sum {
            self.min_sum = self.cumulative_sum;
        }
        let stat = self.cumulative_sum - self.min_sum;
        if stat > self.peak_statistic {
            self.peak_statistic = stat;
        }
        if stat > self.lambda {
            self.drift_detected = true;
        }
        self.drift_detected
    }
}

/// Complete GlassBox report from evaluating live residuals against calibration data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConformalDriftReport {
    /// Fitted split-conformal threshold `q_hat`.
    pub q_hat: f64,
    /// Target miscoverage `alpha`.
    pub alpha: f64,
    /// Total live observations evaluated.
    pub live_count: usize,
    /// Count of live observations exceeding `q_hat`.
    pub out_of_band_count: usize,
    /// Empirical out-of-band rate in `[0.0, 1.0]`.
    pub out_of_band_rate: f64,
    /// Peak Page-Hinkley statistic `max(m_T - M_T)`.
    pub page_hinkley_peak: f64,
    /// Whether Page-Hinkley crossed `lambda`.
    pub page_hinkley_tripped: bool,
    /// Final fail-closed card recheck verdict.
    pub verdict: CardRecheckVerdict,
}

/// Evaluates `live_residuals` against `calibration_residuals` using Split-Conformal bounds and
/// Page-Hinkley sequential drift detection.
#[must_use]
pub fn evaluate_conformal_drift(
    calibration_residuals: &[f64],
    live_residuals: &[f64],
    alpha: f64,
    ph_delta: f64,
    ph_lambda: f64,
) -> ConformalDriftReport {
    let cal = SplitConformalCalibrator::fit(calibration_residuals, alpha);
    let mut ph = PageHinkleyDriftDetector::new(ph_delta, ph_lambda);

    // Warm Page-Hinkley mean on calibration residuals so live shifts stand out immediately.
    for &c in calibration_residuals {
        if c.is_finite() {
            ph.observe(c);
        }
    }
    // Reset trip latch after calibration baseline warm-up.
    ph.drift_detected = false;
    ph.cumulative_sum = 0.0;
    ph.min_sum = 0.0;
    ph.peak_statistic = 0.0;

    let mut live_count = 0usize;
    let mut out_of_band_count = 0usize;
    for &r in live_residuals {
        if !r.is_finite() {
            continue;
        }
        live_count += 1;
        if !cal.is_in_band(r) {
            out_of_band_count += 1;
        }
        ph.observe(r);
    }

    let out_of_band_rate = if live_count == 0 {
        0.0
    } else {
        out_of_band_count as f64 / live_count as f64
    };

    let verdict = if cal.calibration_count == 0
        || ph.drift_detected
        || out_of_band_rate > (cal.alpha * 3.0).min(0.5)
    {
        CardRecheckVerdict::DowngradeToNeedsRecheck
    } else if out_of_band_rate > cal.alpha * 1.5 {
        CardRecheckVerdict::WarnDrift
    } else {
        CardRecheckVerdict::Stable
    };

    ConformalDriftReport {
        q_hat: cal.q_hat,
        alpha: cal.alpha,
        live_count,
        out_of_band_count,
        out_of_band_rate,
        page_hinkley_peak: ph.peak_statistic,
        page_hinkley_tripped: ph.drift_detected,
        verdict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conformal_drift_stays_stable_on_nominal_stream_and_downgrades_on_patch_shift() {
        let calib: Vec<f64> = (1..=40).map(|i| (i as f64) * 0.002).collect();
        let nominal_live: Vec<f64> = (1..=20).map(|i| (i as f64) * 0.003).collect();

        let stable = evaluate_conformal_drift(&calib, &nominal_live, 0.05, 0.01, 0.4);
        assert_eq!(stable.verdict, CardRecheckVerdict::Stable);
        assert!(!stable.page_hinkley_tripped);
        assert!(stable.out_of_band_rate <= 0.05);

        // Simulate a game patch shifting sensor residuals upward by +0.18.
        let shifted_live: Vec<f64> = (0..20).map(|_| 0.22).collect();
        let drifted = evaluate_conformal_drift(&calib, &shifted_live, 0.05, 0.01, 0.4);
        assert_eq!(drifted.verdict, CardRecheckVerdict::DowngradeToNeedsRecheck);
        assert!(drifted.page_hinkley_tripped);
        assert!(drifted.out_of_band_rate > 0.9);
    }
}
