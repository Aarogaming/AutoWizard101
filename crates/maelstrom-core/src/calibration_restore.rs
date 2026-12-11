#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `calibration_restore`: rebuilds the Calibrate tally (per-binding status and pass/failure
//! streaks) from the trial receipts the host already appends to `calibration_trials.jsonl`,
//! so a host restart does not throw away measured progress toward `Verified`.
//!
//! Why: the live record (2026-12-10) lists "the calibration tally and promotions are not
//! persisted across host restarts". `HostCalibrationLedger` keeps its tallies in memory only;
//! after a restart a binding two passes from promotion starts at zero, and a failure streak
//! that should trigger a stall repro is forgotten. Every receipt already carries the
//! resulting `passes_in_a_row`, `failures_in_a_row` and `binding_status`, so the last receipt
//! per binding is that binding's state.
//!
//! Fails closed:
//! - an unreadable line (a write torn by a crash, a hand edit) is skipped and counted, never
//!   guessed at; a line for a binding whose newer lines parsed does not override them;
//! - `Play` receipts never raise a status (only `Calibrate` promotes), and `Play` still reads
//!   the manifest, not this tally, so a restored `Verified` alone authorizes nothing;
//! - receipts stamp `timestamp_ms` on the runner's monotonic clock, which restarts at zero,
//!   so file order, not the timestamp, decides which receipt is latest.
//!
//! Arithmetic only: the caller reads the file and passes its text.

use alloc::collections::BTreeMap;
use alloc::string::String;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::mimicry::BindingStatus;
use crate::onboard_packet::{CalibrationTally, OnboardPermissionMode};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.calibrate.restore-tally",
        inputs: &["calibration-trial-receipts"],
        outputs: &["binding-tallies", "failure-streaks"],
        subscribes: &[],
        publishes: &[DataTopic::Context],
    }],
    calls: &[],
};

/// The receipt fields the restore needs; other fields of the host's `CardTrialReceipt` are
/// ignored, so the receipt can grow without breaking restore.
#[derive(Debug, Deserialize)]
struct ReceiptLine {
    binding_key: String,
    mode: OnboardPermissionMode,
    passes_in_a_row: u32,
    failures_in_a_row: u32,
    binding_status: BindingStatus,
}

/// One binding's state as its latest receipt left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoredBinding {
    /// Status after the latest `Calibrate` receipt (unchanged by `Play` receipts).
    pub status: BindingStatus,
    /// Consecutive passes after the latest receipt.
    pub passes_in_a_row: u32,
    /// Consecutive failures after the latest receipt.
    pub failures_in_a_row: u32,
    /// Receipts read for this binding.
    pub receipts: u32,
}

impl RestoredBinding {
    /// The tally to seed the host ledger with.
    #[must_use]
    pub fn tally(&self) -> CalibrationTally {
        let mut t = CalibrationTally::new(self.status);
        t.passes_in_a_row = self.passes_in_a_row;
        t
    }
}

/// Everything restored from one receipt file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoredCalibration {
    /// Latest state per binding key.
    pub bindings: BTreeMap<String, RestoredBinding>,
    /// Non-empty lines that did not parse as a receipt.
    pub skipped_lines: u32,
}

/// Folds receipt JSONL text (oldest first) into per-binding state.
#[must_use]
pub fn restore_from_receipts(jsonl: &str) -> RestoredCalibration {
    let mut out = RestoredCalibration::default();
    for line in jsonl.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Ok(r) = serde_json::from_str::<ReceiptLine>(line) else {
            out.skipped_lines = out.skipped_lines.saturating_add(1);
            continue;
        };
        let entry = out
            .bindings
            .entry(r.binding_key)
            .or_insert_with(|| RestoredBinding {
                status: r.binding_status,
                passes_in_a_row: 0,
                failures_in_a_row: 0,
                receipts: 0,
            });
        if r.mode == OnboardPermissionMode::Calibrate {
            entry.status = r.binding_status;
        }
        entry.passes_in_a_row = r.passes_in_a_row;
        entry.failures_in_a_row = r.failures_in_a_row;
        entry.receipts = entry.receipts.saturating_add(1);
    }
    out
}
