//! Measured walk step with durable phase receipts (PIPELINE P-35 admission).
//!
//! What it owns: the order of one measured step (start position, key down, acknowledged
//! release, end position) and an append-only JSON-lines receipt file that records each phase
//! *before* the next one starts, each line flushed to disk (`sync_data`).
//!
//! Why: P-35 asks for "durable, distinct phase receipts for starting XYZ, W-down, acknowledged
//! W-up, and ending XYZ, including a fault after dispatch". A transcript kept by the caller
//! is not durable; if the host dies after the key goes down, only a receipt written before the
//! dispatch shows that input may have been sent.
//!
//! Fails closed:
//! - No dispatch without two agreeing start reads (the caller's reader returns `None`
//!   otherwise); that ends as `aborted_before_dispatch`.
//! - `dispatch_begin` is written and synced before any input; if that write fails, nothing
//!   is sent.
//! - A step that was not closed (`done`, `fault` or `aborted_before_dispatch`) blocks every
//!   later step until a person reconciles the file. A step id already in the file is refused.
//!   Steps are never replayed.
//! - A dispatch error, an unclean release or an unread end position after dispatch is a
//!   `fault`, with the reason, never a retry.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.motion.measured-step",
        inputs: &["step-id", "action-id", "hold-ms"],
        outputs: &["step-receipts"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["platform.vision.position-hud"],
};

/// Longest key hold a measured step accepts (ms): P-35 caps the forward step at 350 ms.
pub const MAX_STEP_HOLD_MS: u64 = 350;

/// Phases that close a step. Anything else as a step's last line means it is unreconciled.
const TERMINAL_PHASES: [&str; 3] = ["done", "fault", "aborted_before_dispatch"];

/// Append-only receipt file for measured steps.
pub struct StepReceiptLog {
    path: PathBuf,
}

impl StepReceiptLog {
    /// Uses `path` (created on first write, parent directories included).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The receipt file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every receipt line so far; a missing file is empty. An unparsable line is an error,
    /// because a damaged log cannot prove that no step is open.
    pub fn records(&self) -> Result<Vec<serde_json::Value>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("read {}: {e}", self.path.display())),
        };
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).map_err(|e| format!("damaged receipt line: {e}")))
            .collect()
    }

    /// Refuses a new step when a step is still open or `step_id` was used before.
    pub fn admit(&self, step_id: &str) -> Result<(), String> {
        let records = self.records()?;
        if records
            .iter()
            .any(|r| r.get("step_id").and_then(|v| v.as_str()) == Some(step_id))
        {
            return Err(format!(
                "step '{step_id}' already has receipts; steps are never replayed"
            ));
        }
        if let Some(last) = records.last() {
            let phase = last.get("phase").and_then(|v| v.as_str()).unwrap_or("");
            if !TERMINAL_PHASES.contains(&phase) {
                let open = last.get("step_id").and_then(|v| v.as_str()).unwrap_or("?");
                return Err(format!(
                    "step '{open}' ended at phase '{phase}' without closing; reconcile {} before another step",
                    self.path.display()
                ));
            }
        }
        Ok(())
    }

    /// Appends one receipt line and syncs it to disk before returning.
    pub fn append(&self, record: &serde_json::Value) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("open {}: {e}", self.path.display()))?;
        writeln!(f, "{record}").map_err(|e| format!("write receipt: {e}"))?;
        f.sync_data().map_err(|e| format!("sync receipt: {e}"))
    }
}

/// What the key dispatch reports when it returns without error.
pub struct StepDispatch {
    /// Measured hold, ms.
    pub held_ms: u64,
    /// The actuator holds no keys or buttons after the release.
    pub released_clean: bool,
}

/// Runs one measured step and returns its summary. `read_position` must return a position
/// only when two fresh frames agree (the host's `read-position`). `dispatch` holds the key and
/// releases it. `now_ms` stamps each receipt. Errors writing receipts stop the step; once
/// `dispatch_begin` is on disk every outcome is closed with `done` or `fault`.
pub fn run_measured_step(
    log: &StepReceiptLog,
    step_id: &str,
    action_id: &str,
    hold_ms: u64,
    mut read_position: impl FnMut() -> Result<Option<[i32; 3]>, String>,
    dispatch: impl FnOnce(u64) -> Result<StepDispatch, String>,
    now_ms: impl Fn() -> u64,
) -> Result<serde_json::Value, String> {
    if hold_ms == 0 || hold_ms > MAX_STEP_HOLD_MS {
        return Err(format!("hold_ms must be 1..={MAX_STEP_HOLD_MS}"));
    }
    log.admit(step_id)?;
    let rec = |phase: &str, extra: serde_json::Value| -> Result<(), String> {
        let mut r = serde_json::json!({
            "step_id": step_id, "phase": phase, "action_id": action_id, "t_ms": now_ms(),
        });
        if let (Some(o), serde_json::Value::Object(e)) = (r.as_object_mut(), extra) {
            o.extend(e);
        }
        log.append(&r)
    };

    let start = match read_position() {
        Ok(Some(xyz)) => xyz,
        Ok(None) => {
            rec(
                "aborted_before_dispatch",
                serde_json::json!({ "reason": "start position unread or reads disagree" }),
            )?;
            return Ok(
                serde_json::json!({ "ok": false, "step_id": step_id, "phase": "aborted_before_dispatch", "error": "no consistent start position; no input sent" }),
            );
        }
        Err(e) => {
            rec(
                "aborted_before_dispatch",
                serde_json::json!({ "reason": e }),
            )?;
            return Ok(
                serde_json::json!({ "ok": false, "step_id": step_id, "phase": "aborted_before_dispatch", "error": e }),
            );
        }
    };
    rec("start_xyz", serde_json::json!({ "xyz": start }))?;
    // Written and synced before any input: from here on, input may have been sent.
    rec("dispatch_begin", serde_json::json!({ "hold_ms": hold_ms }))?;

    let fault = |reason: String, extra: serde_json::Value| -> Result<serde_json::Value, String> {
        let mut e = serde_json::json!({ "reason": reason });
        if let (Some(o), serde_json::Value::Object(x)) = (e.as_object_mut(), extra) {
            o.extend(x);
        }
        rec("fault", e)?;
        Ok(serde_json::json!({
            "ok": false, "step_id": step_id, "phase": "fault", "start_xyz": start,
            "error": reason, "action": "reconcile from the receipts; do not replay",
        }))
    };
    let sent = match dispatch(hold_ms) {
        Ok(s) => s,
        Err(e) => {
            return fault(
                format!("dispatch failed after dispatch_begin: {e}"),
                serde_json::Value::Null,
            )
        }
    };
    rec(
        "release_ack",
        serde_json::json!({ "held_ms": sent.held_ms, "released_clean": sent.released_clean }),
    )?;
    if !sent.released_clean {
        return fault(
            "release not clean: actuator still holds input".into(),
            serde_json::Value::Null,
        );
    }

    let end = match read_position() {
        Ok(Some(xyz)) => xyz,
        Ok(None) => {
            return fault(
                "end position unread or reads disagree".into(),
                serde_json::json!({ "held_ms": sent.held_ms }),
            )
        }
        Err(e) => {
            return fault(
                format!("end position: {e}"),
                serde_json::json!({ "held_ms": sent.held_ms }),
            )
        }
    };
    rec("end_xyz", serde_json::json!({ "xyz": end }))?;
    let d = |i: usize| f64::from(end[i] - start[i]);
    let horizontal = (d(0).powi(2) + d(2).powi(2)).sqrt();
    let summary = serde_json::json!({
        "ok": true, "step_id": step_id, "phase": "done", "start_xyz": start, "end_xyz": end,
        "held_ms": sent.held_ms, "horizontal_blocks": horizontal, "dy": end[1] - start[1],
        "receipts": log.path().display().to_string(),
    });
    rec(
        "done",
        serde_json::json!({ "horizontal_blocks": horizontal, "dy": end[1] - start[1] }),
    )?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phases(log: &StepReceiptLog) -> Vec<String> {
        log.records()
            .unwrap()
            .iter()
            .map(|r| r["phase"].as_str().unwrap().to_string())
            .collect()
    }

    fn clean(held: u64) -> Result<StepDispatch, String> {
        Ok(StepDispatch {
            held_ms: held,
            released_clean: true,
        })
    }

    #[test]
    fn a_clean_step_writes_every_phase_in_order_and_measures_distance() {
        let dir = tempfile::tempdir().unwrap();
        let log = StepReceiptLog::new(dir.path().join("r/steps.jsonl"));
        let mut reads = vec![Some([292, 92, 15]), Some([291, 92, 14])];
        let out = run_measured_step(
            &log,
            "s1",
            "MoveForward",
            350,
            || Ok(reads.pop().unwrap()),
            |h| clean(h + 8),
            || 7,
        )
        .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["held_ms"], 358);
        assert!((out["horizontal_blocks"].as_f64().unwrap() - 2f64.sqrt()).abs() < 1e-9);
        assert_eq!(
            phases(&log),
            [
                "start_xyz",
                "dispatch_begin",
                "release_ack",
                "end_xyz",
                "done"
            ]
        );
        // The id cannot be used again.
        assert!(run_measured_step(
            &log,
            "s1",
            "MoveForward",
            350,
            || Ok(Some([0, 0, 0])),
            clean,
            || 8
        )
        .is_err());
    }

    #[test]
    fn no_start_position_means_no_input() {
        let dir = tempfile::tempdir().unwrap();
        let log = StepReceiptLog::new(dir.path().join("steps.jsonl"));
        let mut sent = false;
        let out = run_measured_step(
            &log,
            "s1",
            "MoveForward",
            350,
            || Ok(None),
            |h| {
                sent = true;
                clean(h)
            },
            || 1,
        )
        .unwrap();
        assert_eq!(out["phase"], "aborted_before_dispatch");
        assert!(!sent);
        assert_eq!(phases(&log), ["aborted_before_dispatch"]);
    }

    #[test]
    fn faults_after_dispatch_are_closed_and_never_retried() {
        let dir = tempfile::tempdir().unwrap();
        // The end read fails after the key went down.
        let log = StepReceiptLog::new(dir.path().join("a.jsonl"));
        let mut reads = vec![None, Some([1, 64, 1])];
        let mut calls = 0;
        let out = run_measured_step(
            &log,
            "s1",
            "MoveForward",
            350,
            || Ok(reads.pop().unwrap()),
            |h| {
                calls += 1;
                clean(h)
            },
            || 1,
        )
        .unwrap();
        assert_eq!(out["phase"], "fault");
        assert_eq!(calls, 1);
        assert_eq!(
            phases(&log),
            ["start_xyz", "dispatch_begin", "release_ack", "fault"]
        );
        // A dispatch error is a fault too; so is a release that leaves input held.
        let log = StepReceiptLog::new(dir.path().join("b.jsonl"));
        let out = run_measured_step(
            &log,
            "s1",
            "MoveForward",
            350,
            || Ok(Some([1, 64, 1])),
            |_| Err("focus lost".into()),
            || 1,
        )
        .unwrap();
        assert_eq!(out["phase"], "fault");
        assert_eq!(phases(&log), ["start_xyz", "dispatch_begin", "fault"]);
        let log = StepReceiptLog::new(dir.path().join("c.jsonl"));
        let held = |h| {
            Ok(StepDispatch {
                held_ms: h,
                released_clean: false,
            })
        };
        let out = run_measured_step(
            &log,
            "s1",
            "MoveForward",
            350,
            || Ok(Some([1, 64, 1])),
            held,
            || 1,
        )
        .unwrap();
        assert_eq!(out["phase"], "fault");
        assert_eq!(
            phases(&log),
            ["start_xyz", "dispatch_begin", "release_ack", "fault"]
        );
        // A closed fault does not block the next step with a new id.
        assert!(log.admit("s2").is_ok());
    }

    #[test]
    fn a_step_left_open_by_a_crash_blocks_every_later_step() {
        let dir = tempfile::tempdir().unwrap();
        let log = StepReceiptLog::new(dir.path().join("steps.jsonl"));
        // What a host killed mid-hold leaves behind.
        log.append(
            &serde_json::json!({ "step_id": "s1", "phase": "start_xyz", "xyz": [1, 64, 1] }),
        )
        .unwrap();
        log.append(&serde_json::json!({ "step_id": "s1", "phase": "dispatch_begin" }))
            .unwrap();
        let err = run_measured_step(
            &log,
            "s2",
            "MoveForward",
            350,
            || Ok(Some([1, 64, 1])),
            clean,
            || 1,
        )
        .unwrap_err();
        assert!(err.contains("without closing"), "{err}");
        // A damaged line also blocks, rather than being skipped.
        let bad = StepReceiptLog::new(dir.path().join("bad.jsonl"));
        std::fs::write(bad.path(), "{not json\n").unwrap();
        assert!(bad.admit("s1").is_err());
    }

    #[test]
    fn holds_outside_the_p35_bound_are_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let log = StepReceiptLog::new(dir.path().join("steps.jsonl"));
        for h in [0, MAX_STEP_HOLD_MS + 1] {
            assert!(run_measured_step(
                &log,
                "s1",
                "MoveForward",
                h,
                || Ok(Some([0, 64, 0])),
                clean,
                || 1
            )
            .is_err());
        }
        assert!(log.records().unwrap().is_empty());
    }
}
