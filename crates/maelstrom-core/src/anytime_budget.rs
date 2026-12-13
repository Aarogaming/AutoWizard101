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

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.scheduling.anytime-budget",
        inputs: &["stage-timings"],
        outputs: &["stage-decisions"],
        subscribes: &[crate::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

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

/// Explicit GlassBox outcome for an optional anytime refinement stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnytimeStageOutcome {
    /// Admitted within slack and completed before `total_budget_us`; caller may adopt refinement.
    AdmittedOnTime,
    /// Admitted predictively, but actual runtime exceeded `total_budget_us`; discard refinement
    /// and preserve the already-committed safe baseline.
    CompletedLateDiscardRefinement,
    /// Skipped before execution because `estimated_p99_us` exceeded remaining slack.
    SkippedInsufficientSlack,
    /// Skipped because the mandatory safe reflex baseline had not yet been committed.
    SkippedBaselineUncommitted,
}

/// Explicit per-tick audit decision for an optional anytime refinement stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnytimeStageDecision {
    /// Stage identifier.
    pub stage_id: String,
    /// Estimated `p99_us` consulted by PGS.
    pub estimated_p99_us: u32,
    /// Whether the stage's refined output is usable (`true` iff `AdmittedOnTime`).
    pub admitted: bool,
    /// Explicit GlassBox outcome including late-overrun discard.
    pub outcome: AnytimeStageOutcome,
    /// Actual microseconds spent (`0` if skipped).
    pub actual_us: u32,
    /// Microseconds past `total_budget_us` (`0` unless `CompletedLateDiscardRefinement`).
    pub overrun_us: u32,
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
    /// Count of stages whose late refinement was discarded to protect the tick deadline.
    pub late_discards: usize,
    /// Ordered GlassBox log of optional stage admission/skip/late-discard decisions.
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
            late_discards: 0,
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

    /// Evaluates whether an optional refinement stage fits in remaining slack and verifies that
    /// its actual completion time did not overrun `total_budget_us`.
    ///
    /// Returns `true` **only** on [`AnytimeStageOutcome::AdmittedOnTime`]; late overruns are
    /// flagged [`AnytimeStageOutcome::CompletedLateDiscardRefinement`] so the caller keeps the
    /// safe baseline.
    pub fn evaluate_stage(
        &mut self,
        stage_id: &str,
        estimated_p99_us: u32,
        actual_us_if_run: u32,
    ) -> bool {
        if !self.baseline_committed {
            self.decisions.push(AnytimeStageDecision {
                stage_id: stage_id.to_string(),
                estimated_p99_us,
                admitted: false,
                outcome: AnytimeStageOutcome::SkippedBaselineUncommitted,
                actual_us: 0,
                overrun_us: 0,
            });
            return false;
        }
        if estimated_p99_us > self.remaining_slack_us() {
            self.decisions.push(AnytimeStageDecision {
                stage_id: stage_id.to_string(),
                estimated_p99_us,
                admitted: false,
                outcome: AnytimeStageOutcome::SkippedInsufficientSlack,
                actual_us: 0,
                overrun_us: 0,
            });
            return false;
        }

        self.elapsed_us = self.elapsed_us.saturating_add(actual_us_if_run);
        if self.elapsed_us > self.total_budget_us {
            let overrun_us = self.elapsed_us.saturating_sub(self.total_budget_us);
            self.late_discards = self.late_discards.saturating_add(1);
            self.decisions.push(AnytimeStageDecision {
                stage_id: stage_id.to_string(),
                estimated_p99_us,
                admitted: false,
                outcome: AnytimeStageOutcome::CompletedLateDiscardRefinement,
                actual_us: actual_us_if_run,
                overrun_us,
            });
            false
        } else {
            self.decisions.push(AnytimeStageDecision {
                stage_id: stage_id.to_string(),
                estimated_p99_us,
                admitted: true,
                outcome: AnytimeStageOutcome::AdmittedOnTime,
                actual_us: actual_us_if_run,
                overrun_us: 0,
            });
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anytime_budget_enforces_baseline_first_skips_slack_and_discards_late_overruns() {
        let mut prof = StageTimingProfile::new("goap");
        for i in 1..=64u32 {
            prof.record_us(i * 100);
        }
        assert!(prof.p99_us() >= 6_300);

        let mut tick = AnytimeTickBudget::new(10_000);
        // Optional stages cannot run before safe baseline is committed.
        assert!(!tick.evaluate_stage("bytetrack", 800, 750));
        assert_eq!(
            tick.decisions[0].outcome,
            AnytimeStageOutcome::SkippedBaselineUncommitted
        );

        tick.commit_safe_baseline(1_200);
        assert_eq!(tick.remaining_slack_us(), 8_800);

        // Fits in slack and finishes on time -> admitted.
        assert!(tick.evaluate_stage("bytetrack", 1_000, 900));
        assert_eq!(
            tick.decisions[1].outcome,
            AnytimeStageOutcome::AdmittedOnTime
        );
        assert_eq!(tick.remaining_slack_us(), 7_900);

        // Exceeds remaining slack -> deterministically skipped.
        assert!(!tick.evaluate_stage("heavy_rollout", 9_000, 9_000));
        assert_eq!(
            tick.decisions[2].outcome,
            AnytimeStageOutcome::SkippedInsufficientSlack
        );

        // Regression for AUDIT.md probe: budget=1000, baseline=200, est=700, actual=1600 ->
        // must discard late refinement and preserve safe baseline.
        let mut late_tick = AnytimeTickBudget::new(1_000);
        late_tick.commit_safe_baseline(200);
        assert!(!late_tick.evaluate_stage("ocr", 700, 1_600));
        assert_eq!(late_tick.late_discards, 1);
        assert_eq!(
            late_tick.decisions[0].outcome,
            AnytimeStageOutcome::CompletedLateDiscardRefinement
        );
        assert_eq!(late_tick.decisions[0].overrun_us, 800);
    }
}
