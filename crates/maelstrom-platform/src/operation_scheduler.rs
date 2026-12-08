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

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.operations.schedule",
        inputs: &["operation-requests"],
        outputs: &["journal-entries", "state"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Actions,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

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

/// Durable binding from a stable caller `request_id` to the exact `operation_id` and `kind`
/// allocated for its first attempt (`LOST-PIPE-REPLY`, `EXPLICIT-RETRY-AFTER-EFFECT`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallerRequestBinding {
    pub request_id: String,
    pub operation_id: String,
    pub kind: String,
    pub created_ms: u64,
}

/// Fail-closed lookup result for a stable caller `request_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallerRequestLookup {
    /// No persisted binding exists for this `request_id`.
    NotFound,
    /// Bound operation reached a verified non-interrupted terminal state (`Succeeded`, `Failed`, `Cancelled`).
    Terminal {
        binding: CallerRequestBinding,
        state: OperationState,
        entries: Vec<OperationJournalEntry>,
    },
    /// Bound operation was `Interrupted`, left non-terminal, or has a missing/damaged journal:
    /// external outcome is unknown and the caller must verify the external effect before retrying.
    ReconciliationRequired {
        binding: CallerRequestBinding,
        state: Option<OperationState>,
        reason: String,
    },
}

/// Outcome returned by [`DurableOperationScheduler::run_sequential_with_request_id`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SequentialRunOutcome {
    /// Executed a new sequential operation under `operation_id`.
    Executed {
        operation_id: String,
        state: OperationState,
    },
    /// Replayed an existing verified terminal result for `request_id` without re-executing `work`.
    ReplayedTerminal {
        operation_id: String,
        request_id: String,
        state: OperationState,
        entries: Vec<OperationJournalEntry>,
    },
}

/// Validates a caller-supplied idempotency key (`1..=128` trimmed printable chars).
pub fn validate_request_id(raw: &str) -> Result<&str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() != raw.len() || trimmed.len() > 128 {
        return Err(
            "invalid request_id: must be 1..=128 non-blank characters without surrounding whitespace"
                .into(),
        );
    }
    if trimmed.chars().any(char::is_control) {
        return Err("invalid request_id: control characters are not permitted".into());
    }
    Ok(trimmed)
}

/// Exclusive single-owner durable operation scheduler.
pub struct DurableOperationScheduler {
    data_root: PathBuf,
    _lock_file: File,
    _ops_lock_file: File,
    pending_count: usize,
    reconciled_interrupted: Vec<String>,
    damaged_journals: Vec<DamagedOperationJournal>,
    pacing_envelope: Option<maelstrom_core::durable_scheduler::SessionPacingEnvelope>,
    active_elapsed_ms: u64,
    cooldown_started_ms: Option<u64>,
}

impl DurableOperationScheduler {
    /// Opens the single-owner durable scheduler over `data_root`, acquiring exclusive non-blocking
    /// OS locks on both `<data_root>/scheduler.lock` and `<data_root>/operations/scheduler.lock`
    /// so neither a second Rust host nor a legacy scheduler can share the root concurrently.
    pub fn open(data_root: &Path, now_ms: u64) -> Result<Self, String> {
        let ops_dir = data_root.join("operations");
        fs::create_dir_all(&ops_dir).map_err(|e| format!("create operations dir: {e}"))?;
        let lock_path = data_root.join("scheduler.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| format!("open scheduler.lock: {e}"))?;
        lock_scheduler_file(&lock_file)?;

        let ops_lock_path = ops_dir.join("scheduler.lock");
        let ops_lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&ops_lock_path)
            .map_err(|e| format!("open operations/scheduler.lock: {e}"))?;
        lock_scheduler_file(&ops_lock_file)?;

        let (reconciled_interrupted, damaged_journals) =
            reconcile_interrupted_journals(data_root, now_ms)?;
        Ok(Self {
            data_root: data_root.to_path_buf(),
            _lock_file: lock_file,
            _ops_lock_file: ops_lock_file,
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

    /// Scans `<data_root>/operations/` (including `seq_highwater.txt` written by high-rate
    /// lightweight ticks) for previously persisted host operation journals (`step-<N>`, `tick-<N>`,
    /// `scan-<N>`) and returns the highest sequence number `N` (`0` if none exist). Used on host
    /// startup so restarts never reuse or append to an earlier process's operation journal (`E-015d`).
    pub fn highest_prefixed_operation_seq(&self) -> u64 {
        let ops_dir = self.data_root.join("operations");
        let mut max_seq: u64 = fs::read_to_string(ops_dir.join("seq_highwater.txt"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let Ok(entries) = fs::read_dir(&ops_dir) else {
            return max_seq;
        };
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

    /// Records a high-rate bounded perception tick (`run_bounded_tick`) under the scheduler's queue
    /// capacity and session-pacing envelope without creating `operations/tick-<N>/` directories or
    /// blocking the 60 Hz frame loop on `3x sync_all()` NVMe flushes. Persists the monotonic
    /// high-water sequence to `operations/seq_highwater.txt` via buffered OS page-cache write so
    /// host restarts preserve monotonic `step_counter` continuity (`E-015d`).
    pub fn record_lightweight_tick(
        &mut self,
        seq: u64,
        now_ms: u64,
    ) -> Result<OperationState, String> {
        if self.pending_count >= MAX_QUEUE_CAPACITY {
            return Err("scheduler queue capacity (32) exceeded".into());
        }
        if let Some(env) = self.pacing_envelope {
            if env.must_cooldown(self.active_elapsed_ms) {
                if let Some(start_ms) = self.cooldown_started_ms {
                    if now_ms.saturating_sub(start_ms) >= env.cooldown_ms {
                        self.active_elapsed_ms = 0;
                        self.cooldown_started_ms = None;
                    } else {
                        return Ok(OperationState::Failed);
                    }
                } else {
                    self.cooldown_started_ms = Some(now_ms);
                    return Ok(OperationState::Failed);
                }
            }
        }
        let ops_dir = self.data_root.join("operations");
        fs::create_dir_all(&ops_dir).map_err(|e| format!("create ops dir: {e}"))?;
        let prev = fs::read_to_string(ops_dir.join("seq_highwater.txt"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if seq > prev {
            fs::write(ops_dir.join("seq_highwater.txt"), seq.to_string())
                .map_err(|e| format!("write seq_highwater: {e}"))?;
        }
        Ok(OperationState::Succeeded)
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
        // E-015d & EXPLICIT-RETRY-AFTER-EFFECT: refuse to append a fresh sequential run onto an
        // existing operation journal. When the existing journal is interrupted, non-terminal, empty,
        // or damaged, return an explicit `reconciliation-required` error instead of advising a
        // fresh ID (which would risk duplicating an unknown external effect).
        let journal_path = self
            .data_root
            .join("operations")
            .join(operation_id)
            .join("journal.jsonl");
        if journal_path.exists() {
            return Err(classify_existing_journal_refusal(
                operation_id,
                &journal_path,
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
        // The slot is given back whether or not the journal could be written.
        self.pending_count += 1;
        let outcome = self.run_journaled(operation_id, kind, cancel, now_ms, work);
        self.pending_count = self.pending_count.saturating_sub(1);
        outcome
    }

    fn run_journaled<F>(
        &self,
        operation_id: &str,
        kind: &str,
        cancel: &Arc<AtomicBool>,
        now_ms: u64,
        work: F,
    ) -> Result<OperationState, String>
    where
        F: FnOnce(&Arc<AtomicBool>) -> Result<String, String>,
    {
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

    fn request_key_path(&self, request_id: &str) -> PathBuf {
        let digest = crate::client_preflight::sha256_hex(request_id.as_bytes());
        self.data_root
            .join("operations")
            .join("request_keys")
            .join(format!("{digest}.json"))
    }

    /// Looks up a previously submitted stable caller `request_id` (`LOST-PIPE-REPLY`).
    ///
    /// Fails closed to [`CallerRequestLookup::ReconciliationRequired`] whenever the linked
    /// operation journal is `Interrupted`, non-terminal, empty, missing, or damaged.
    pub fn lookup_request_id(&self, request_id: &str) -> Result<CallerRequestLookup, String> {
        let key = validate_request_id(request_id)?;
        let path = self.request_key_path(key);
        if !path.is_file() {
            return Ok(CallerRequestLookup::NotFound);
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("read request key '{}': {e}", path.display()))?;
        let binding: CallerRequestBinding = serde_json::from_str(&raw)
            .map_err(|e| format!("reconciliation-required: damaged request key '{key}': {e}"))?;
        if binding.request_id != key {
            return Err(format!(
                "reconciliation-required: request key digest collision for '{key}'"
            ));
        }
        let journal_path = self
            .data_root
            .join("operations")
            .join(&binding.operation_id)
            .join("journal.jsonl");
        if !journal_path.is_file() {
            return Ok(CallerRequestLookup::ReconciliationRequired {
                binding,
                state: None,
                reason:
                    "bound operation journal is missing; verify external effect before retrying"
                        .into(),
            });
        }
        match read_journal_file(&journal_path) {
            Err(err) => Ok(CallerRequestLookup::ReconciliationRequired {
                binding,
                state: None,
                reason: format!(
                    "bound operation journal is damaged ({err}); verify external effect before retrying"
                ),
            }),
            Ok(entries) => match entries.last() {
                None => Ok(CallerRequestLookup::ReconciliationRequired {
                    binding,
                    state: None,
                    reason:
                        "bound operation journal is empty; verify external effect before retrying"
                            .into(),
                }),
                Some(last)
                    if !last.state.is_terminal() || last.state == OperationState::Interrupted =>
                {
                    let st = last.state;
                    Ok(CallerRequestLookup::ReconciliationRequired {
                        binding,
                        state: Some(st),
                        reason: format!(
                            "bound operation ended in {st:?} with unknown external outcome; verify external effect before retrying"
                        ),
                    })
                }
                Some(last) => Ok(CallerRequestLookup::Terminal {
                    binding,
                    state: last.state,
                    entries,
                }),
            },
        }
    }

    /// Persists the `request_id -> operation_id` binding before work starts, so crash recovery
    /// always finds it. The operation directory is created first: sequence recovery counts
    /// directories, so a restart cannot hand this ID to another request while its journal is
    /// still unwritten, which would replay that request's result as this one's.
    fn reserve_request(
        &self,
        key: &str,
        operation_id: &str,
        kind: &str,
        now_ms: u64,
    ) -> Result<(), String> {
        let ops_dir = self.data_root.join("operations");
        fs::create_dir_all(&ops_dir).map_err(|e| format!("create operations dir: {e}"))?;
        fs::create_dir(ops_dir.join(operation_id))
            .map_err(|e| format!("reserve operation_id '{operation_id}': {e}"))?;
        let key_path = self.request_key_path(key);
        if let Some(parent) = key_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create request_keys dir: {e}"))?;
        }
        let binding = CallerRequestBinding {
            request_id: key.to_string(),
            operation_id: operation_id.to_string(),
            kind: kind.to_string(),
            created_ms: now_ms,
        };
        let encoded =
            serde_json::to_string(&binding).map_err(|e| format!("serialize request key: {e}"))?;
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&key_path)
            .map_err(|e| format!("create request key '{key}': {e}"))?;
        f.write_all(encoded.as_bytes())
            .map_err(|e| format!("write request key '{key}': {e}"))?;
        f.sync_all()
            .map_err(|e| format!("flush request key '{key}': {e}"))
    }

    /// Executes one bounded operation sequentially with optional stable caller `request_id`
    /// idempotency (`LOST-PIPE-REPLY` + `EXPLICIT-RETRY-AFTER-EFFECT`).
    ///
    /// - Replaying a `request_id` whose operation reached `Succeeded`/`Failed`/`Cancelled` returns
    ///   [`SequentialRunOutcome::ReplayedTerminal`] without invoking `work` (and refuses if `kind`
    ///   differs).
    /// - Replaying a `request_id` whose operation was `Interrupted`, left non-terminal, or has a
    ///   missing/damaged journal fails closed with `"reconciliation-required: ..."` without
    ///   invoking `work`.
    /// - For a new `request_id`, persists the `request_id -> operation_id` binding with `sync_all`
    ///   *before* starting `work` so a mid-operation crash is guaranteed to resolve as
    ///   `ReconciliationRequired` on retry.
    pub fn run_sequential_with_request_id<F>(
        &mut self,
        operation_id: &str,
        request_id: Option<&str>,
        kind: &str,
        cancel: &Arc<AtomicBool>,
        now_ms: u64,
        work: F,
    ) -> Result<SequentialRunOutcome, String>
    where
        F: FnOnce(&Arc<AtomicBool>) -> Result<String, String>,
    {
        if let Some(raw_key) = request_id {
            let key = validate_request_id(raw_key)?;
            match self.lookup_request_id(key)? {
                CallerRequestLookup::Terminal {
                    binding,
                    state,
                    entries,
                } => {
                    if binding.kind != kind {
                        return Err(format!(
                            "request_id '{key}' is already bound to kind '{}' (operation_id '{}'), not '{kind}'",
                            binding.kind, binding.operation_id
                        ));
                    }
                    return Ok(SequentialRunOutcome::ReplayedTerminal {
                        operation_id: binding.operation_id,
                        request_id: binding.request_id,
                        state,
                        entries,
                    });
                }
                CallerRequestLookup::ReconciliationRequired {
                    binding,
                    state,
                    reason,
                } => {
                    return Err(format!(
                        "reconciliation-required: request_id '{}' (operation_id '{}', state={state:?}): {reason}",
                        binding.request_id, binding.operation_id
                    ));
                }
                CallerRequestLookup::NotFound => {
                    if self.pending_count >= MAX_QUEUE_CAPACITY {
                        return Err("scheduler queue capacity (32) exceeded".into());
                    }
                    let journal_path = self
                        .data_root
                        .join("operations")
                        .join(operation_id)
                        .join("journal.jsonl");
                    if journal_path.exists() {
                        return Err(classify_existing_journal_refusal(
                            operation_id,
                            &journal_path,
                        ));
                    }
                    self.reserve_request(key, operation_id, kind, now_ms)?;
                }
            }
        }
        let state = self.run_sequential(operation_id, kind, cancel, now_ms, work)?;
        Ok(SequentialRunOutcome::Executed {
            operation_id: operation_id.to_string(),
            state,
        })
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
        if workflow_id.trim().is_empty()
            || workflow_id.contains("..")
            || workflow_id.contains('/')
            || workflow_id.contains('\\')
            || workflow_id.contains(':')
        {
            return Err("invalid workflow_id".to_string());
        }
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

fn classify_existing_journal_refusal(operation_id: &str, journal_path: &Path) -> String {
    match read_journal_file(journal_path) {
        Err(err) => format!(
            "reconciliation-required: operation_id '{operation_id}' has a damaged journal ({err}) with unknown external outcome; verify external effect before retrying"
        ),
        Ok(records) => match records.last() {
            None => format!(
                "reconciliation-required: operation_id '{operation_id}' has an empty journal with unknown external outcome; verify external effect before retrying"
            ),
            Some(last)
                if !last.state.is_terminal() || last.state == OperationState::Interrupted =>
            {
                format!(
                    "reconciliation-required: operation_id '{operation_id}' ended in {:?} with unknown external outcome; verify external effect before retrying",
                    last.state
                )
            }
            Some(last) => format!(
                "operation_id '{operation_id}' already reached terminal state {:?}; inspect its journal before issuing a new operation",
                last.state
            ),
        },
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
        let dir_op_id = entry.file_name().to_string_lossy().to_string();
        let journal_path = entry.path().join("journal.jsonl");
        if !journal_path.is_file() {
            let legacy_dir = entry.path().join("journal");
            if legacy_dir.is_dir() {
                reconcile_legacy_dir_journal(
                    &dir_op_id,
                    &legacy_dir,
                    &journal_path,
                    now_ms,
                    &mut interrupted,
                    &mut damaged,
                )?;
            }
            continue;
        }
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

/// Reconciles a legacy directory-style operation journal (`operations/<id>/journal/*.json`) once
/// by inspecting sorted JSON entries and writing a terminal `journal.jsonl` record if interrupted.
fn reconcile_legacy_dir_journal(
    dir_op_id: &str,
    legacy_dir: &Path,
    journal_path: &Path,
    now_ms: u64,
    interrupted: &mut Vec<String>,
    damaged: &mut Vec<DamagedOperationJournal>,
) -> Result<(), String> {
    let mut json_files: Vec<PathBuf> = fs::read_dir(legacy_dir)
        .map_err(|e| format!("read legacy journal dir {}: {e}", legacy_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    json_files.sort();

    let mut last_kind = String::from("legacy");
    let mut last_terminal = false;
    for jf in &json_files {
        let raw = match fs::read_to_string(jf) {
            Ok(s) => s,
            Err(err) => {
                damaged.push(DamagedOperationJournal {
                    operation_id: dir_op_id.to_string(),
                    error: format!("read {}: {err}", jf.display()),
                });
                return Ok(());
            }
        };
        let parsed: serde_json::Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(err) => {
                damaged.push(DamagedOperationJournal {
                    operation_id: dir_op_id.to_string(),
                    error: format!("parse {}: {err}", jf.display()),
                });
                return Ok(());
            }
        };
        if let Some(k) = parsed
            .get("kind")
            .or_else(|| parsed.get("Kind"))
            .and_then(|v| v.as_str())
        {
            last_kind = k.to_string();
        }
        let state_str = parsed
            .get("state")
            .or_else(|| parsed.get("State"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        last_terminal = matches!(
            state_str.trim().to_ascii_lowercase().as_str(),
            "succeeded" | "completed" | "failed" | "cancelled" | "canceled" | "interrupted"
        );
    }

    if !json_files.is_empty() && last_terminal {
        return Ok(());
    }

    let rec = OperationJournalEntry {
        operation_id: dir_op_id.to_string(),
        kind: last_kind,
        state: OperationState::Interrupted,
        timestamp_ms: now_ms,
        detail: "reconciled-legacy-dir-journal-on-startup".into(),
    };
    let line = serde_json::to_string(&rec).map_err(|e| format!("serialize legacy: {e}"))?;
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(journal_path)
        .map_err(|e| format!("reconcile legacy open: {e}"))?;
    writeln!(f, "{line}").map_err(|e| format!("reconcile legacy write: {e}"))?;
    f.sync_all()
        .map_err(|e| format!("reconcile legacy flush: {e}"))?;
    interrupted.push(dir_op_id.to_string());
    Ok(())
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
            // Reusing an existing operation ID must fail closed instead of appending onto it,
            // and must never advise blindly allocating a fresh ID.
            let dup = sched
                .run_sequential("step-1", "deck.step", &cancel, 13, |_| Ok("dup".into()))
                .expect_err("duplicate operation_id must be rejected");
            assert!(dup.contains("already reached terminal state"), "{dup}");
            assert!(!dup.contains("allocate a fresh ID"), "{dup}");
            assert_eq!(sched.read_journal("step-1").expect("read").len(), 3);
        }

        let reopened = DurableOperationScheduler::open(dir.path(), 20).expect("reopen");
        assert_eq!(reopened.highest_prefixed_operation_seq(), 4);
    }

    #[test]
    fn interrupted_and_request_id_retries_require_reconciliation_and_replay_terminals_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cancel = Arc::new(AtomicBool::new(false));

        // 1. Completed request_id replays terminal result without re-running work, and rejects kind mismatch.
        let mut executions = 0usize;
        {
            let mut sched = DurableOperationScheduler::open(dir.path(), 10).expect("open 1");
            let first = sched
                .run_sequential_with_request_id(
                    "step-1",
                    Some("req-complete-1"),
                    "deck.step",
                    &cancel,
                    11,
                    |_| {
                        executions += 1;
                        Ok("done".into())
                    },
                )
                .expect("first run");
            assert_eq!(
                first,
                SequentialRunOutcome::Executed {
                    operation_id: "step-1".into(),
                    state: OperationState::Succeeded,
                }
            );
            assert_eq!(executions, 1);

            let replay = sched
                .run_sequential_with_request_id(
                    "step-2",
                    Some("req-complete-1"),
                    "deck.step",
                    &cancel,
                    12,
                    |_| {
                        executions += 1;
                        Ok("must-not-run".into())
                    },
                )
                .expect("replay terminal");
            match replay {
                SequentialRunOutcome::ReplayedTerminal {
                    operation_id,
                    request_id,
                    state,
                    entries,
                } => {
                    assert_eq!(operation_id, "step-1");
                    assert_eq!(request_id, "req-complete-1");
                    assert_eq!(state, OperationState::Succeeded);
                    assert_eq!(entries.len(), 3);
                }
                other => panic!("expected ReplayedTerminal, got {other:?}"),
            }
            assert_eq!(executions, 1, "replayed request must not re-run work");

            let wrong_kind = sched
                .run_sequential_with_request_id(
                    "tick-2",
                    Some("req-complete-1"),
                    "host.tick",
                    &cancel,
                    13,
                    |_| Ok("must-not-run".into()),
                )
                .expect_err("kind mismatch must fail closed");
            assert!(wrong_kind.contains("already bound to kind"), "{wrong_kind}");
        }

        // 2. Seed an interrupted operation bound to `req-crashed-2` and verify both same-ID and
        //    fresh-ID retries fail closed with `reconciliation-required` (never advising fresh ID).
        {
            let sched = DurableOperationScheduler::open(dir.path(), 20).expect("open 2");
            let key_dir = dir.path().join("operations").join("request_keys");
            fs::create_dir_all(&key_dir).expect("mkdir keys");
            let digest = crate::client_preflight::sha256_hex(b"req-crashed-2");
            fs::write(
                key_dir.join(format!("{digest}.json")),
                serde_json::to_string(&CallerRequestBinding {
                    request_id: "req-crashed-2".into(),
                    operation_id: "step-2".into(),
                    kind: "deck.step".into(),
                    created_ms: 21,
                })
                .expect("serialize binding"),
            )
            .expect("write binding");
            sched
                .append_journal("step-2", "deck.step", OperationState::Queued, 21, "queued")
                .expect("q");
            sched
                .append_journal(
                    "step-2",
                    "deck.step",
                    OperationState::Running,
                    22,
                    "started",
                )
                .expect("r");
        }

        let mut reopened = DurableOperationScheduler::open(dir.path(), 30).expect("reopen 3");
        assert_eq!(reopened.reconciled_interrupted(), &["step-2"]);

        let same_id_err = reopened
            .run_sequential("step-2", "deck.step", &cancel, 31, |_| Ok("dup".into()))
            .expect_err("interrupted same-ID retry must require reconciliation");
        assert!(
            same_id_err.contains("reconciliation-required"),
            "{same_id_err}"
        );
        assert!(
            !same_id_err.contains("allocate a fresh ID"),
            "{same_id_err}"
        );

        let lookup = reopened
            .lookup_request_id("req-crashed-2")
            .expect("lookup crashed");
        assert!(
            matches!(
                lookup,
                CallerRequestLookup::ReconciliationRequired {
                    state: Some(OperationState::Interrupted),
                    ..
                }
            ),
            "{lookup:?}"
        );

        let fresh_id_same_key_err = reopened
            .run_sequential_with_request_id(
                "step-3",
                Some("req-crashed-2"),
                "deck.step",
                &cancel,
                32,
                |_| panic!("must never execute work while reconciliation is required"),
            )
            .expect_err("interrupted request_id retry must require reconciliation");
        assert!(
            fresh_id_same_key_err.contains("reconciliation-required"),
            "{fresh_id_same_key_err}"
        );
        assert!(
            !fresh_id_same_key_err.contains("allocate a fresh ID"),
            "{fresh_id_same_key_err}"
        );
    }

    #[test]
    fn journal_write_failures_do_not_use_up_the_queue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cancel = Arc::new(AtomicBool::new(false));
        let mut sched = DurableOperationScheduler::open(dir.path(), 10).expect("open");
        // A file where the operation directory belongs makes the first journal write fail.
        fs::write(dir.path().join("operations").join("blocked"), "x").expect("block");
        for _ in 0..=MAX_QUEUE_CAPACITY {
            let why = sched
                .run_sequential("blocked", "deck.step", &cancel, 11, |_| {
                    panic!("must not run unjournaled work")
                })
                .expect_err("journal cannot be written");
            assert!(why.contains("create op dir"), "{why}");
        }
        assert_eq!(
            sched.run_sequential("step-1", "deck.step", &cancel, 12, |_| Ok("ok".into())),
            Ok(OperationState::Succeeded)
        );
    }

    #[test]
    fn a_request_reserved_before_a_crash_keeps_its_operation_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let sched = DurableOperationScheduler::open(dir.path(), 10).expect("open 1");
            // The process dies after the binding is durable and before the journal exists.
            sched
                .reserve_request("req-early-crash", "step-1", "deck.step", 11)
                .expect("reserve");
        }
        let reopened = DurableOperationScheduler::open(dir.path(), 20).expect("open 2");
        assert_eq!(reopened.highest_prefixed_operation_seq(), 1);
        assert!(matches!(
            reopened
                .lookup_request_id("req-early-crash")
                .expect("lookup"),
            CallerRequestLookup::ReconciliationRequired { state: None, .. }
        ));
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

    #[test]
    fn load_workflow_resume_step_rejects_traversal_workflow_ids() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sched = DurableOperationScheduler::open(dir.path(), 1_000).expect("open");
        for bad in ["", "  ", "../escape", "a/b", "a\\b", "C:drive"] {
            assert!(
                sched.load_workflow_resume_step(bad).is_err(),
                "expected refusal for '{bad}'"
            );
        }
        assert_eq!(sched.load_workflow_resume_step("safe-wf").unwrap(), 0);
    }

    #[test]
    fn scheduler_interlocks_operations_subdir_lock_and_reconciles_legacy_dir_journal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ops_dir = dir.path().join("operations");
        fs::create_dir_all(&ops_dir).expect("mkdir operations");

        #[cfg(windows)]
        {
            let ext_lock = OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .open(ops_dir.join("scheduler.lock"))
                .expect("open ext lock");
            lock_scheduler_file(&ext_lock).expect("lock ext");
            assert!(
                DurableOperationScheduler::open(dir.path(), 500).is_err(),
                "external operations/scheduler.lock must block DurableOperationScheduler::open"
            );
            drop(ext_lock);
        }

        // Legacy C# unfinished directory journal (`operations/legacy-1/journal/001.json`)
        let leg_dir = ops_dir.join("legacy-1").join("journal");
        fs::create_dir_all(&leg_dir).expect("mkdir legacy journal");
        fs::write(
            leg_dir.join("001.json"),
            r#"{"Kind":"w101.dance","State":"Running"}"#,
        )
        .expect("write legacy running");

        {
            let sched = DurableOperationScheduler::open(dir.path(), 600).expect("open 1");
            assert_eq!(sched.reconciled_interrupted(), &["legacy-1"]);
            let entries = sched.read_journal("legacy-1").expect("read reconciled");
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].state, OperationState::Interrupted);
            assert_eq!(entries[0].kind, "w101.dance");
        }

        // Reopening reports legacy-1 zero additional times because journal.jsonl is now terminal.
        let sched2 = DurableOperationScheduler::open(dir.path(), 601).expect("open 2");
        assert!(sched2.reconciled_interrupted().is_empty());
    }
}
