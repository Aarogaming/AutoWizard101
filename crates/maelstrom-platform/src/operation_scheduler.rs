//! `operation_scheduler`: Single-owner durable operation scheduler & append-only JSONL
//! `OperationJournal` matching `ProjectMaelstrom.Utilities.OperationScheduler` +
//! `OperationJournal.cs`.
//!
//! Invariants:
//! - Exclusive OS lock on `<data_root>/scheduler.lock` (`LockFileEx`).
//! - Append-only durable per-operation journal (`operations/<op_id>/journal.jsonl`, `sync_all`).
//! - Startup reconciliation marks unfinished `Queued`/`Running` operations as `Interrupted`
//!   (never auto-restarts).
//! - Bounded queue capacity (`MAX_QUEUE_CAPACITY = 32`), single sequential worker, cooperative cancel.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub const MAX_QUEUE_CAPACITY: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Interrupted,
}

impl OperationState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Cancelled | Self::Interrupted
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationJournalEntry {
    pub operation_id: String,
    pub kind: String,
    pub state: OperationState,
    pub timestamp_ms: u64,
    pub detail: String,
}

/// Exclusive single-owner durable operation scheduler.
pub struct DurableOperationScheduler {
    data_root: PathBuf,
    _lock_file: File,
    pending_count: usize,
    reconciled_interrupted: Vec<String>,
}

impl DurableOperationScheduler {
    pub fn open(data_root: &Path, now_ms: u64) -> Result<Self, String> {
        fs::create_dir_all(data_root.join("operations"))
            .map_err(|e| format!("create operations dir: {e}"))?;
        let lock_path = data_root.join("scheduler.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| format!("open scheduler.lock: {e}"))?;
        lock_scheduler_file(&lock_file)?;

        let reconciled_interrupted = reconcile_interrupted_journals(data_root, now_ms)?;
        Ok(Self {
            data_root: data_root.to_path_buf(),
            _lock_file: lock_file,
            pending_count: 0,
            reconciled_interrupted,
        })
    }

    pub fn reconciled_interrupted(&self) -> &[String] {
        &self.reconciled_interrupted
    }

    pub fn append_journal(
        &self,
        operation_id: &str,
        kind: &str,
        state: OperationState,
        timestamp_ms: u64,
        detail: impl Into<String>,
    ) -> Result<(), String> {
        let dir = self.data_root.join("operations").join(operation_id);
        fs::create_dir_all(&dir).map_err(|e| format!("create op dir: {e}"))?;
        let path = dir.join("journal.jsonl");
        let entry = OperationJournalEntry {
            operation_id: operation_id.to_string(),
            kind: kind.to_string(),
            state,
            timestamp_ms,
            detail: detail.into(),
        };
        let line = serde_json::to_string(&entry).map_err(|e| format!("serialize journal: {e}"))?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("open journal: {e}"))?;
        writeln!(f, "{line}").map_err(|e| format!("write journal: {e}"))?;
        f.sync_all().map_err(|e| format!("flush journal: {e}"))
    }

    /// Executes one bounded operation sequentially under the scheduler's exclusive lock,
    /// recording `Queued -> Running -> (Succeeded | Failed | Cancelled)` durably.
    pub fn run_sequential<F>(
        &mut self,
        operation_id: &str,
        kind: &str,
        cancel: &Arc<AtomicBool>,
        now_ms: u64,
        work: F,
    ) -> Result<OperationState, String>
    where
        F: FnOnce(&Arc<AtomicBool>) -> Result<String, String>,
    {
        if self.pending_count >= MAX_QUEUE_CAPACITY {
            return Err("scheduler queue capacity (32) exceeded".into());
        }
        self.pending_count += 1;
        self.append_journal(operation_id, kind, OperationState::Queued, now_ms, "queued")?;

        let final_state = if cancel.load(Ordering::Acquire) {
            self.append_journal(
                operation_id,
                kind,
                OperationState::Cancelled,
                now_ms,
                "cancelled-before-start",
            )?;
            OperationState::Cancelled
        } else {
            self.append_journal(
                operation_id,
                kind,
                OperationState::Running,
                now_ms,
                "started",
            )?;
            match work(cancel) {
                Ok(msg) if cancel.load(Ordering::Acquire) => {
                    self.append_journal(
                        operation_id,
                        kind,
                        OperationState::Cancelled,
                        now_ms,
                        msg,
                    )?;
                    OperationState::Cancelled
                }
                Ok(msg) => {
                    self.append_journal(
                        operation_id,
                        kind,
                        OperationState::Succeeded,
                        now_ms,
                        msg,
                    )?;
                    OperationState::Succeeded
                }
                Err(err) => {
                    let st = if cancel.load(Ordering::Acquire) {
                        OperationState::Cancelled
                    } else {
                        OperationState::Failed
                    };
                    self.append_journal(operation_id, kind, st, now_ms, err)?;
                    st
                }
            }
        };

        self.pending_count = self.pending_count.saturating_sub(1);
        Ok(final_state)
    }

    pub fn read_journal(&self, operation_id: &str) -> Result<Vec<OperationJournalEntry>, String> {
        read_journal_file(
            &self
                .data_root
                .join("operations")
                .join(operation_id)
                .join("journal.jsonl"),
        )
    }

    /// Evaluates one PLC card scan + `WindowedWatchdog` + `<1 ms` `ACH` cycle inside the durable
    /// sequential journal (`PROP-PLC-01` + `PROP-WATCHDOG-01`), recording committed cycle counts
    /// on nominal runs and structured abort/escalation diagnostics on veto or watchdog trip.
    pub fn run_guarded_card_scan(
        &mut self,
        operation_id: &str,
        supervisor: &mut maelstrom_core::plc_watchdog_supervisor::CardScanSupervisor,
        req: maelstrom_core::plc_watchdog_supervisor::CardScanRequest<'_>,
        cancel: &Arc<AtomicBool>,
    ) -> Result<
        (
            OperationState,
            Option<maelstrom_core::plc_watchdog_supervisor::CardScanEvaluation>,
        ),
        String,
    > {
        let now_ms = req.now_ms;
        let kind = format!("plc.scan.{}", req.card_id);
        let mut eval_slot: Option<maelstrom_core::plc_watchdog_supervisor::CardScanEvaluation> =
            None;
        let state = self.run_sequential(operation_id, &kind, cancel, now_ms, |_| {
            let eval = supervisor.evaluate_card_scan(req);
            let outcome = match (&eval.committed_cycle, &eval.callout) {
                (Err(abort), _) => Err(format!("scan-aborted:{abort:?}")),
                (Ok(cycle), Some(callout)) => Err(format!(
                    "scan-escalated:cycle={cycle}:reason={:?}:ach={:?}",
                    callout.reason, callout.ach_hypothesis
                )),
                (Ok(cycle), None) => Ok(format!(
                    "scan-committed:cycle={cycle}:energized={}",
                    eval.dry_run.energized_rung_count
                )),
            };
            eval_slot = Some(eval);
            outcome
        })?;
        Ok((state, eval_slot))
    }
}

fn read_journal_file(path: &Path) -> Result<Vec<OperationJournalEntry>, String> {
    let f = File::open(path).map_err(|e| format!("open journal {}: {e}", path.display()))?;
    let mut entries = Vec::new();
    for line in BufReader::new(f).lines() {
        let line = line.map_err(|e| format!("read journal line: {e}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let entry: OperationJournalEntry =
            serde_json::from_str(&line).map_err(|e| format!("parse journal entry: {e}"))?;
        entries.push(entry);
    }
    Ok(entries)
}

fn reconcile_interrupted_journals(data_root: &Path, now_ms: u64) -> Result<Vec<String>, String> {
    let ops_dir = data_root.join("operations");
    let mut interrupted = Vec::new();
    let entries = match fs::read_dir(&ops_dir) {
        Ok(e) => e,
        Err(_) => return Ok(interrupted),
    };
    for entry in entries.flatten() {
        let journal_path = entry.path().join("journal.jsonl");
        if !journal_path.is_file() {
            continue;
        }
        let Ok(records) = read_journal_file(&journal_path) else {
            continue;
        };
        let Some(last) = records.last() else {
            continue;
        };
        if !last.state.is_terminal() {
            let rec = OperationJournalEntry {
                operation_id: last.operation_id.clone(),
                kind: last.kind.clone(),
                state: OperationState::Interrupted,
                timestamp_ms: now_ms,
                detail: "reconciled-interrupted-on-startup".into(),
            };
            let line = serde_json::to_string(&rec).map_err(|e| format!("serialize: {e}"))?;
            let mut f = OpenOptions::new()
                .append(true)
                .open(&journal_path)
                .map_err(|e| format!("reconcile open: {e}"))?;
            writeln!(f, "{line}").map_err(|e| format!("reconcile write: {e}"))?;
            f.sync_all().map_err(|e| format!("reconcile flush: {e}"))?;
            interrupted.push(last.operation_id.clone());
        }
    }
    interrupted.sort();
    Ok(interrupted)
}

#[cfg(windows)]
fn lock_scheduler_file(file: &File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows::Win32::System::IO::OVERLAPPED;

    let mut overlapped = OVERLAPPED::default();
    unsafe {
        LockFileEx(
            HANDLE(file.as_raw_handle()),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            Some(0),
            1,
            0,
            &mut overlapped,
        )
        .map_err(|e| format!("another OperationScheduler already owns this root: {e}"))
    }
}

#[cfg(not(windows))]
fn lock_scheduler_file(_file: &File) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduler_enforces_lock_reconciles_crash_and_journals_cancellation() {
        let tmp = tempfile::tempdir().expect("tempdir");

        // Simulate a crashed prior run whose journal stopped at Running.
        let crashed_dir = tmp.path().join("operations").join("op-crashed-1");
        fs::create_dir_all(&crashed_dir).unwrap();
        let crashed_entry = OperationJournalEntry {
            operation_id: "op-crashed-1".into(),
            kind: "w101.observe".into(),
            state: OperationState::Running,
            timestamp_ms: 100,
            detail: "started".into(),
        };
        fs::write(
            crashed_dir.join("journal.jsonl"),
            format!("{}\n", serde_json::to_string(&crashed_entry).unwrap()),
        )
        .unwrap();

        let mut sched = DurableOperationScheduler::open(tmp.path(), 500).expect("open");
        assert_eq!(sched.reconciled_interrupted(), &["op-crashed-1"]);
        assert_eq!(
            sched
                .read_journal("op-crashed-1")
                .unwrap()
                .last()
                .unwrap()
                .state,
            OperationState::Interrupted
        );

        // Second concurrent open on same root must fail closed.
        assert!(DurableOperationScheduler::open(tmp.path(), 501).is_err());

        // Normal run succeeds and journals Queued -> Running -> Succeeded.
        let cancel = Arc::new(AtomicBool::new(false));
        let st = sched
            .run_sequential("op-ok-2", "w101.deck", &cancel, 600, |_| Ok("done".into()))
            .expect("run");
        assert_eq!(st, OperationState::Succeeded);
        let j = sched.read_journal("op-ok-2").unwrap();
        assert_eq!(j.len(), 3);
        assert_eq!(j[2].state, OperationState::Succeeded);

        // Pre-cancelled run transitions Queued -> Cancelled without executing work.
        let cancel_now = Arc::new(AtomicBool::new(true));
        let st2 = sched
            .run_sequential("op-cancel-3", "w101.deck", &cancel_now, 700, |_| {
                panic!("must not run cancelled work")
            })
            .expect("cancel");
        assert_eq!(st2, OperationState::Cancelled);

        // Guarded PLC card scan journals Succeeded on nominal window and Failed on watchdog timeout.
        let mut sup = maelstrom_core::plc_watchdog_supervisor::CardScanSupervisor::default();
        let tags = std::collections::BTreeMap::new();
        let (scan_ok, eval_ok) = sched
            .run_guarded_card_scan(
                "op-scan-4",
                &mut sup,
                maelstrom_core::plc_watchdog_supervisor::CardScanRequest {
                    card_id: "nav.walk",
                    rungs: &[],
                    input_tags: &tags,
                    delta_time_ms: 16.0,
                    proper_elapsed_ms: 200,
                    now_ms: 800,
                    supervisor_paused: false,
                    hard_stop_or_takeover: false,
                    ach_evidence: maelstrom_core::ach_diagnosis::AchSensorEvidence::default(),
                    valid_next_card_ids: vec!["safe.idle_recover".into()],
                },
                &cancel,
            )
            .expect("guarded scan ok");
        assert_eq!(scan_ok, OperationState::Succeeded);
        assert_eq!(eval_ok.expect("eval").committed_cycle, Ok(1));

        let (scan_esc, eval_esc) = sched
            .run_guarded_card_scan(
                "op-scan-5",
                &mut sup,
                maelstrom_core::plc_watchdog_supervisor::CardScanRequest {
                    card_id: "nav.walk",
                    rungs: &[],
                    input_tags: &tags,
                    delta_time_ms: 16.0,
                    proper_elapsed_ms: 9_000,
                    now_ms: 900,
                    supervisor_paused: false,
                    hard_stop_or_takeover: false,
                    ach_evidence: maelstrom_core::ach_diagnosis::AchSensorEvidence {
                        window_focused: true,
                        flow_stagnant: true,
                        ..Default::default()
                    },
                    valid_next_card_ids: vec!["nav.strafe".into()],
                },
                &cancel,
            )
            .expect("guarded scan escalated");
        assert_eq!(scan_esc, OperationState::Failed);
        assert!(eval_esc.expect("eval").callout.is_some());
    }
}
