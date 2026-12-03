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

/// Summary returned by [`DurableOperationScheduler::evaluate_pacing_and_misfires`] (`PROP-DURABLE-SCHED-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchedulerPacingReport {
    pub active_elapsed_ms: u64,
    pub must_cooldown: bool,
    pub resolved_misfires: u32,
    pub next_edf_task_id: Option<String>,
}

/// Unreadable or torn operation journal discovered during startup reconciliation (`P-17`).
/// Never silently skipped and never blindly appended onto corrupt bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DamagedOperationJournal {
    pub operation_id: String,
    pub error: String,
}

/// Exclusive single-owner durable operation scheduler.
pub struct DurableOperationScheduler {
    data_root: PathBuf,
    _lock_file: File,
    pending_count: usize,
    reconciled_interrupted: Vec<String>,
    damaged_journals: Vec<DamagedOperationJournal>,
    pacing_envelope: Option<maelstrom_core::durable_scheduler::SessionPacingEnvelope>,
    active_elapsed_ms: u64,
    cooldown_started_ms: Option<u64>,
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

        let (reconciled_interrupted, damaged_journals) =
            reconcile_interrupted_journals(data_root, now_ms)?;
        Ok(Self {
            data_root: data_root.to_path_buf(),
            _lock_file: lock_file,
            pending_count: 0,
            reconciled_interrupted,
            damaged_journals,
            pacing_envelope: None,
            active_elapsed_ms: 0,
            cooldown_started_ms: None,
        })
    }

    pub fn reconciled_interrupted(&self) -> &[String] {
        &self.reconciled_interrupted
    }

    /// Returns any torn or unreadable operation journals encountered on startup reconciliation.
    pub fn damaged_journals(&self) -> &[DamagedOperationJournal] {
        &self.damaged_journals
    }

    /// Scans `<data_root>/operations/` for previously persisted host operation journals
    /// (`step-<N>`, `tick-<N>`, `scan-<N>`) and returns the highest sequence number `N` (`0` if
    /// none exist). Used on host startup so restarts never reuse or append to an earlier process's
    /// operation journal (`E-015d`).
    pub fn highest_prefixed_operation_seq(&self) -> u64 {
        let ops_dir = self.data_root.join("operations");
        let Ok(entries) = fs::read_dir(&ops_dir) else {
            return 0;
        };
        let mut max_seq: u64 = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(s) = name.to_str() else {
                continue;
            };
            let suffix = s
                .strip_prefix("step-")
                .or_else(|| s.strip_prefix("tick-"))
                .or_else(|| s.strip_prefix("scan-"));
            if let Some(num_str) = suffix {
                if let Ok(n) = num_str.parse::<u64>() {
                    max_seq = max_seq.max(n);
                }
            }
        }
        max_seq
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
        // E-015d: refuse to append a fresh sequential run onto an existing operation journal.
        let journal_path = self
            .data_root
            .join("operations")
            .join(operation_id)
            .join("journal.jsonl");
        if journal_path.exists() {
            return Err(format!(
                "operation_id '{operation_id}' already has an existing journal; allocate a fresh ID"
            ));
        }
        if let Some(env) = self.pacing_envelope {
            if env.must_cooldown(self.active_elapsed_ms) {
                if let Some(start_ms) = self.cooldown_started_ms {
                    if now_ms.saturating_sub(start_ms) >= env.cooldown_ms {
                        self.active_elapsed_ms = 0;
                        self.cooldown_started_ms = None;
                    } else {
                        self.append_journal(
                            operation_id,
                            kind,
                            OperationState::Failed,
                            now_ms,
                            "session-pacing-cooldown-required",
                        )?;
                        return Ok(OperationState::Failed);
                    }
                } else {
                    self.cooldown_started_ms = Some(now_ms);
                    self.append_journal(
                        operation_id,
                        kind,
                        OperationState::Failed,
                        now_ms,
                        "session-pacing-cooldown-required",
                    )?;
                    return Ok(OperationState::Failed);
                }
            }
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

    /// Configures or clears the per-workspace [`SessionPacingEnvelope`] (`PROP-DURABLE-SCHED-01`).
    /// Strictly in-process — never uses Windows Task Scheduler (`schtasks`).
    pub fn configure_session_pacing(
        &mut self,
        envelope: Option<maelstrom_core::durable_scheduler::SessionPacingEnvelope>,
    ) {
        self.pacing_envelope = envelope;
        if envelope.is_none() {
            self.cooldown_started_ms = None;
        }
    }

    /// Accumulates active continuous runtime (`ms`) against any configured [`SessionPacingEnvelope`].
    pub fn record_active_runtime(&mut self, delta_ms: u64, now_ms: u64) {
        self.active_elapsed_ms = self.active_elapsed_ms.saturating_add(delta_ms);
        if let Some(env) = self.pacing_envelope {
            if env.must_cooldown(self.active_elapsed_ms) && self.cooldown_started_ms.is_none() {
                self.cooldown_started_ms = Some(now_ms);
            }
        }
    }

    /// Evaluates [`SessionPacingEnvelope`], [`MisfirePolicy`], and Earliest Deadline First (`EDF`)
    /// arbitration in one deterministic call.
    pub fn evaluate_pacing_and_misfires(
        &self,
        policy: maelstrom_core::durable_scheduler::MisfirePolicy,
        missed_count: u32,
        tasks: &[maelstrom_core::durable_scheduler::ScheduledDeadlineTask],
    ) -> SchedulerPacingReport {
        use maelstrom_core::durable_scheduler::{pick_earliest_deadline, resolve_misfires};
        let must_cooldown = self
            .pacing_envelope
            .is_some_and(|env| env.must_cooldown(self.active_elapsed_ms));
        let resolved_misfires = if must_cooldown {
            0
        } else {
            resolve_misfires(policy, missed_count)
        };
        let next_edf_task_id = if must_cooldown {
            None
        } else {
            pick_earliest_deadline(tasks).map(|t| t.task_id.clone())
        };
        SchedulerPacingReport {
            active_elapsed_ms: self.active_elapsed_ms,
            must_cooldown,
            resolved_misfires,
            next_edf_task_id,
        }
    }

    /// Persists a committed [`WorkflowEventLog`] milestone to disk (`sync_all`) and returns the
    /// next step index (`resume_from_step()`) for crash-tolerant durable execution.
    pub fn commit_workflow_milestone(
        &self,
        workflow_id: &str,
        step_index: usize,
        card_id: &str,
    ) -> Result<usize, String> {
        use maelstrom_core::durable_scheduler::WorkflowEventLog;
        if workflow_id.trim().is_empty()
            || workflow_id.contains("..")
            || workflow_id.contains('/')
            || workflow_id.contains('\\')
        {
            return Err("invalid workflow_id".to_string());
        }
        let dir = self.data_root.join("operations").join(workflow_id);
        fs::create_dir_all(&dir).map_err(|e| format!("create workflow dir: {e}"))?;
        let path = dir.join("workflow_milestones.json");
        let mut log: WorkflowEventLog = if path.is_file() {
            let raw = fs::read_to_string(&path).map_err(|e| format!("read milestones: {e}"))?;
            serde_json::from_str(&raw).map_err(|e| format!("parse milestones: {e}"))?
        } else {
            WorkflowEventLog::default()
        };
        log.record_commit(step_index, card_id);
        let next_step = log.resume_from_step();
        let serialized =
            serde_json::to_string(&log).map_err(|e| format!("serialize milestones: {e}"))?;
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&path)
            .map_err(|e| format!("open milestones: {e}"))?;
        f.write_all(serialized.as_bytes())
            .map_err(|e| format!("write milestones: {e}"))?;
        f.sync_all().map_err(|e| format!("flush milestones: {e}"))?;
        Ok(next_step)
    }

    /// Reads the durable resume step index (`0` when no milestones exist) for `workflow_id`.
    pub fn load_workflow_resume_step(&self, workflow_id: &str) -> Result<usize, String> {
        use maelstrom_core::durable_scheduler::WorkflowEventLog;
        let path = self
            .data_root
            .join("operations")
            .join(workflow_id)
            .join("workflow_milestones.json");
        if !path.is_file() {
            return Ok(0);
        }
        let raw = fs::read_to_string(&path).map_err(|e| format!("read milestones: {e}"))?;
        let log: WorkflowEventLog =
            serde_json::from_str(&raw).map_err(|e| format!("parse milestones: {e}"))?;
        Ok(log.resume_from_step())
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

/// Startup reconciliation over `<data_root>/operations/*/journal.jsonl`:
/// - Non-terminal (`Queued`/`Running`) journals receive a synced `Interrupted` record (never auto-restarted).
/// - Empty 0-byte/whitespace-only journals (process loss after file creation, before first write)
///   receive a synced `Interrupted` record tagged with the directory's `operation_id`.
/// - Unparseable/torn journals are recorded in `damaged` and left untouched (fail closed, no silent skip).
fn reconcile_interrupted_journals(
    data_root: &Path,
    now_ms: u64,
) -> Result<(Vec<String>, Vec<DamagedOperationJournal>), String> {
    let ops_dir = data_root.join("operations");
    let mut interrupted = Vec::new();
    let mut damaged = Vec::new();
    let entries = match fs::read_dir(&ops_dir) {
        Ok(e) => e,
        Err(_) => return Ok((interrupted, damaged)),
    };
    for entry in entries.flatten() {
        let journal_path = entry.path().join("journal.jsonl");
        if !journal_path.is_file() {
            continue;
        }
        let dir_op_id = entry.file_name().to_string_lossy().to_string();
        let records = match read_journal_file(&journal_path) {
            Ok(r) => r,
            Err(err) => {
                damaged.push(DamagedOperationJournal {
                    operation_id: dir_op_id,
                    error: err,
                });
                continue;
            }
        };
        let rec = match records.last() {
            None => OperationJournalEntry {
                operation_id: dir_op_id,
                kind: "unknown".into(),
                state: OperationState::Interrupted,
                timestamp_ms: now_ms,
                detail: "reconciled-empty-journal-on-startup".into(),
            },
            Some(last) if !last.state.is_terminal() => OperationJournalEntry {
                operation_id: last.operation_id.clone(),
                kind: last.kind.clone(),
                state: OperationState::Interrupted,
                timestamp_ms: now_ms,
                detail: "reconciled-interrupted-on-startup".into(),
            },
            Some(_) => continue,
        };
        let line = serde_json::to_string(&rec).map_err(|e| format!("serialize: {e}"))?;
        let mut f = OpenOptions::new()
            .append(true)
            .open(&journal_path)
            .map_err(|e| format!("reconcile open: {e}"))?;
        writeln!(f, "{line}").map_err(|e| format!("reconcile write: {e}"))?;
        f.sync_all().map_err(|e| format!("reconcile flush: {e}"))?;
        interrupted.push(rec.operation_id);
    }
    interrupted.sort();
    damaged.sort_by(|a, b| a.operation_id.cmp(&b.operation_id));
    Ok((interrupted, damaged))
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
    // SAFETY: `file` is a live open lockfile handle and `overlapped` is a zeroed stack struct valid for the non-blocking `LockFileEx` call.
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

        // Tier-4 PROP-DURABLE-SCHED-01: SessionPacingEnvelope blocks unattended loops until cooldown,
        // evaluates MisfirePolicy + EDF, and persists durable WorkflowEventLog milestones across restarts.
        sched.configure_session_pacing(Some(
            maelstrom_core::durable_scheduler::SessionPacingEnvelope {
                max_continuous_ms: 1_000,
                cooldown_ms: 500,
            },
        ));
        sched.record_active_runtime(1_000, 1_000);
        let paced_blocked = sched
            .run_sequential("op-paced-6", "w101.farm", &cancel, 1_200, |_| {
                panic!("must not run during mandatory pacing cooldown")
            })
            .expect("pacing check");
        assert_eq!(paced_blocked, OperationState::Failed);

        // After 500ms cooldown elapses (now_ms = 1_600), execution is permitted again.
        let paced_resumed = sched
            .run_sequential("op-paced-7", "w101.farm", &cancel, 1_600, |_| {
                Ok("resumed-after-cooldown".into())
            })
            .expect("pacing resume");
        assert_eq!(paced_resumed, OperationState::Succeeded);

        let edf_rep = sched.evaluate_pacing_and_misfires(
            maelstrom_core::durable_scheduler::MisfirePolicy::Coalesce,
            5,
            &[
                maelstrom_core::durable_scheduler::ScheduledDeadlineTask {
                    task_id: "garden".into(),
                    deadline_ms: 9_000,
                },
                maelstrom_core::durable_scheduler::ScheduledDeadlineTask {
                    task_id: "pet".into(),
                    deadline_ms: 2_000,
                },
            ],
        );
        assert_eq!(edf_rep.resolved_misfires, 1);
        assert_eq!(edf_rep.next_edf_task_id.as_deref(), Some("pet"));

        assert_eq!(
            sched
                .commit_workflow_milestone("wf-route-1", 0, "enter_commons")
                .expect("milestone 0"),
            1
        );
        assert_eq!(
            sched
                .commit_workflow_milestone("wf-route-1", 1, "cross_ravenwood")
                .expect("milestone 1"),
            2
        );
        assert_eq!(
            sched
                .load_workflow_resume_step("wf-route-1")
                .expect("load resume"),
            2
        );
    }

    #[test]
    fn scheduler_recovers_max_prefixed_seq_and_refuses_reusing_operation_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut sched = DurableOperationScheduler::open(dir.path(), 10).expect("open 1");
            assert_eq!(sched.highest_prefixed_operation_seq(), 0);
            assert_eq!(
                sched
                    .run_sequential("step-1", "deck.step", &cancel, 11, |_| Ok("ok".into()))
                    .expect("step-1"),
                OperationState::Succeeded
            );
            assert_eq!(
                sched
                    .run_sequential("tick-4", "host.tick", &cancel, 12, |_| Ok("ok".into()))
                    .expect("tick-4"),
                OperationState::Succeeded
            );
            // Reusing an existing operation ID must fail closed instead of appending onto it.
            let dup = sched
                .run_sequential("step-1", "deck.step", &cancel, 13, |_| Ok("dup".into()))
                .expect_err("duplicate operation_id must be rejected");
            assert!(dup.contains("already has an existing journal"), "{dup}");
            assert_eq!(sched.read_journal("step-1").expect("read").len(), 3);
        }

        let reopened = DurableOperationScheduler::open(dir.path(), 20).expect("reopen");
        assert_eq!(reopened.highest_prefixed_operation_seq(), 4);
    }

    #[test]
    fn reconciliation_handles_empty_and_torn_journals_without_silent_skip_or_corruption() {
        let dir = tempfile::tempdir().expect("tempdir");

        // 1. Empty 0-byte journal (crash right after create before first writeln).
        let empty_dir = dir.path().join("operations").join("step-2");
        fs::create_dir_all(&empty_dir).expect("mkdir step-2");
        fs::write(empty_dir.join("journal.jsonl"), "").expect("write empty");

        // 2. Torn trailing JSON line (crash mid-write).
        let torn_dir = dir.path().join("operations").join("step-5");
        fs::create_dir_all(&torn_dir).expect("mkdir step-5");
        let torn_raw = "{\"operation_id\":\"step-5\",\"kind\":\"deck.step\",\"state\":\"queued\",\"timestamp_ms\":10,\"detail\":\"queued\"}\n{\"operation_id\":\"step-5\",\"state\":\"run";
        fs::write(torn_dir.join("journal.jsonl"), torn_raw).expect("write torn");

        {
            let sched = DurableOperationScheduler::open(dir.path(), 999).expect("open 1");
            assert_eq!(sched.reconciled_interrupted(), &["step-2"]);
            let empty_entries = sched.read_journal("step-2").expect("read step-2");
            assert_eq!(empty_entries.len(), 1);
            assert_eq!(empty_entries[0].state, OperationState::Interrupted);
            assert_eq!(
                empty_entries[0].detail,
                "reconciled-empty-journal-on-startup"
            );

            assert_eq!(sched.damaged_journals().len(), 1);
            assert_eq!(sched.damaged_journals()[0].operation_id, "step-5");
            // Torn file must remain unmodified (never blindly appended onto corrupt bytes).
            assert_eq!(
                fs::read_to_string(torn_dir.join("journal.jsonl")).expect("read torn raw"),
                torn_raw
            );
            // Sequence counter still advances past both empty and damaged journals.
            assert_eq!(sched.highest_prefixed_operation_seq(), 5);
        }

        // Second restart is idempotent for step-2 (already terminal Interrupted) and still reports step-5 damaged.
        let sched2 = DurableOperationScheduler::open(dir.path(), 1_000).expect("open 2");
        assert!(sched2.reconciled_interrupted().is_empty());
        assert_eq!(sched2.read_journal("step-2").expect("read 2").len(), 1);
        assert_eq!(sched2.damaged_journals().len(), 1);
        assert_eq!(sched2.damaged_journals()[0].operation_id, "step-5");
    }
}
