#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `anytime_budget`: `copper-rs`-inspired Anytime Computation & Profile-Guided Scheduling (`PGS`)
//! tick budget gate (`PROP-PLC-01`, `PROP-SOAK-01`, `PROP-RUST-ECOSYSTEM-01`).
//!
//! # GlassBox Guarantees
//! 1. **Mandatory Safe Baseline First:** Every tick commits a fast safe reflex baseline
//!    (`SafetyVeto` + `HysteresisMonitor` + `SDF`/hold) *before* any optional refinement stage
//!    (`ByteTrack`, `GOAP`, `OnlineTernarySom`) is even considered.
//! 2. **Bounded PGS Slack Check:** Optional stages execute strictly when
//!    `elapsed_us + stage_p99_us <= total_budget_us`; if OS or capture jitter shrinks tick slack,
//!    remaining optional stages are deterministically skipped and logged with zero overrun.
//! 3. **Zero Unbounded Growth:** [`StageTimingProfile`] uses a fixed 64-slot ring buffer.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Fixed rolling window size (`64` ticks) for per-stage `p99_us` profiling.
pub const PGS_WINDOW_SIZE: usize = 64;

/// Fixed-size rolling latency profiler for one pipeline stage (`0` heap growth after init).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageTimingProfile {
    /// Human-readable stage identifier (e.g., `"bytetrack"`, `"goap"`, `"ternary_som"`).
    pub stage_id: String,
    samples: Vec<u32>,
    cursor: usize,
    /// Total observations recorded.
    pub total_observations: u64,
}

impl StageTimingProfile {
    /// Creates an empty 64-slot timing profile for `stage_id`.
    #[must_use]
    pub fn new(stage_id: impl Into<String>) -> Self {
        Self {
            stage_id: stage_id.into(),
            samples: Vec::with_capacity(PGS_WINDOW_SIZE),
            cursor: 0,
            total_observations: 0,
        }
    }

    /// Records one stage duration (`us`) into the fixed 64-slot ring.
    pub fn record_us(&mut self, duration_us: u32) {
        if self.samples.len() < PGS_WINDOW_SIZE {
            self.samples.push(duration_us);
        } else {
            self.samples[self.cursor] = duration_us;
            self.cursor = (self.cursor + 1) % PGS_WINDOW_SIZE;
        }
        self.total_observations = self.total_observations.saturating_add(1);
    }

    /// Computes the exact empirical `p99_us` over the current rolling window (`0` if empty).
    #[must_use]
    pub fn p99_us(&self) -> u32 {
        if self.samples.is_empty() {
            return 0;
        }
        let mut sorted = self.samples.clone();
        sorted.sort_unstable();
        let idx = ((sorted.len() * 99) / 100).min(sorted.len() - 1);
        sorted[idx]
    }
}

/// Explicit per-tick audit decision for an optional anytime refinement stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnytimeStageDecision {
    /// Stage identifier.
    pub stage_id: String,
    /// Estimated `p99_us` consulted by PGS.
    pub estimated_p99_us: u32,
    /// Whether the stage was admitted within remaining slack.
    pub admitted: bool,
    /// Actual microseconds spent (`0` if skipped).
    pub actual_us: u32,
}

/// Per-tick Anytime Computation budget tracker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnytimeTickBudget {
    /// Total tick budget in microseconds (e.g., `16_600` us for 60 Hz).
    pub total_budget_us: u32,
    /// Elapsed microseconds consumed so far in this tick.
    pub elapsed_us: u32,
    /// Whether the mandatory safe baseline has been committed.
    pub baseline_committed: bool,
    /// Ordered GlassBox log of optional stage admission/skip decisions.
    pub decisions: Vec<AnytimeStageDecision>,
}

impl AnytimeTickBudget {
    /// Starts a new tick budget (`total_budget_us` clamped to `>= 500` us).
    #[must_use]
    pub fn new(total_budget_us: u32) -> Self {
        Self {
            total_budget_us: total_budget_us.max(500),
            elapsed_us: 0,
            baseline_committed: false,
            decisions: Vec::new(),
        }
    }

    /// Commits the mandatory safe reflex baseline and accounts for its latency.
    pub fn commit_safe_baseline(&mut self, baseline_us: u32) {
        self.baseline_committed = true;
        self.elapsed_us = self.elapsed_us.saturating_add(baseline_us);
    }

    /// Remaining slack in microseconds before the hard tick deadline.
    #[must_use]
    pub fn remaining_slack_us(&self) -> u32 {
        self.total_budget_us.saturating_sub(self.elapsed_us)
    }

    /// Returns `true` iff the safe baseline is committed and `estimated_p99_us` fits in slack.
    #[must_use]
    pub fn can_admit_stage(&self, estimated_p99_us: u32) -> bool {
        self.baseline_committed && estimated_p99_us <= self.remaining_slack_us()
    }

    /// Evaluates whether an optional refinement stage fits in remaining slack, recording either
    /// admission (with `actual_us`) or deterministic skip (`0` us).
    pub fn evaluate_stage(
        &mut self,
        stage_id: &str,
        estimated_p99_us: u32,
        actual_us_if_run: u32,
    ) -> bool {
        if self.can_admit_stage(estimated_p99_us) {
            self.elapsed_us = self.elapsed_us.saturating_add(actual_us_if_run);
            self.decisions.push(AnytimeStageDecision {
                stage_id: stage_id.to_string(),
                estimated_p99_us,
                admitted: true,
                actual_us: actual_us_if_run,
            });
            true
        } else {
            self.decisions.push(AnytimeStageDecision {
                stage_id: stage_id.to_string(),
                estimated_p99_us,
                admitted: false,
                actual_us: 0,
            });
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anytime_budget_enforces_baseline_first_and_skips_stages_exceeding_pgs_slack() {
        let mut prof = StageTimingProfile::new("goap");
        for i in 1..=64u32 {
            prof.record_us(i * 100);
        }
        assert!(prof.p99_us() >= 6_300);

        let mut tick = AnytimeTickBudget::new(10_000);
        // Optional stages cannot run before safe baseline is committed.
        assert!(!tick.evaluate_stage("bytetrack", 800, 750));

        tick.commit_safe_baseline(1_200);
        assert_eq!(tick.remaining_slack_us(), 8_800);

        // Fits in slack -> admitted.
        assert!(tick.evaluate_stage("bytetrack", 1_000, 900));
        assert_eq!(tick.remaining_slack_us(), 7_900);

        // Exceeds remaining slack -> deterministically skipped, safe baseline preserved.
        assert!(!tick.evaluate_stage("heavy_rollout", 9_000, 9_000));
        assert_eq!(tick.remaining_slack_us(), 7_900);
        assert_eq!(tick.decisions.len(), 3);
        assert!(!tick.decisions[2].admitted);
    }
}
