#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Advisory machine-readable devops queue validator and capacity reviewer
//! (`PROP-DEVOPS-ADVISORY-QUEUE-01`, Slices S1–S7).
//!
//! # Authority & Safety Boundary
//! - **Advisory only (`advisory_only == true`):** Reports ready candidates, lane capacity,
//!   unmet prerequisites, attempt conflicts, and 24-hour staleness warnings.
//! - **Never mutates `docs/coordination/claims.json`**, never auto-claims tasks, never performs
//!   TTL takeover, and never introduces a runtime scheduler or desktop input owner.
//! - Compiles under `--no-default-features` (`std` + `serde` + `serde_json` only) so the git
//!   pre-commit gate binary stays fast and self-contained.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[cfg(feature = "runtime-checks")]
use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};
use serde::{Deserialize, Serialize};

/// Tooling module registry descriptor when built with `runtime-checks`.
#[cfg(feature = "runtime-checks")]
#[allow(dead_code)]
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "xtask.coordination.devops-queue",
        inputs: &["dev-queue-json"],
        outputs: &["advisory-schedule-review"],
        subscribes: &[DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

/// Canonical schema version for `dev-queue.json` / `dev-queue.example.json`.
pub const DEV_QUEUE_SCHEMA_V1: u32 = 1;

/// Advisory Report schema version emitted by `cargo xtask dev-schedule-review`.
pub const ADVISORY_SCHEDULE_REPORT_SCHEMA_V1: &str = "dev-schedule-review-v1";

/// Lifecycle states in the coordinator-owned advisory dev queue (`Slice S1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DevTaskStatus {
    /// Eligible for recommendation once all `depends_on` receipts are satisfied.
    Ready,
    /// Currently claimed by an implementer lane.
    Claimed,
    /// Implementation complete; awaiting cross-family review / qualification.
    Review,
    /// Explicitly blocked on external scope, live window, or unresolved conflict.
    Blocked,
    /// Gate passed and verified by a distinct `reviewer_seat` with a pinned receipt.
    Done,
}

/// Advisory contributor role card (`Slice S5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevRole {
    /// Writes bounded code and unit tests inside declared `owned_paths`.
    Implementer,
    /// Cross-checks diff against spec and GlassBox contracts.
    Reviewer,
    /// Verifies evidence, receipts, and negative controls.
    Auditor,
    /// Attempts to falsify assumptions with adversarial fixtures.
    Skeptic,
}

/// Advisory handoff framing lens (`Slice S5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevLens {
    /// Minimal direct implementation focus.
    Direct,
    /// Adversarial falsification focus.
    Skeptic,
    /// Smallest-diff surgical constraint focus.
    Minimal,
    /// Cold-handoff spec & receipt completeness focus.
    Handoff,
}

/// Single task row inside [`DevQueueFile`] (`Slice S1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DevQueueItem {
    /// Unique stable task identifier.
    pub task_id: String,
    /// Workstream identifier (`"CORE-DELIVERY"`).
    pub scope: String,
    /// Current queue lifecycle state.
    pub status: DevTaskStatus,
    /// Assigned agent seat when `Claimed`, `Review`, or `Done`.
    pub owner: Option<String>,
    /// Target git branch.
    pub branch: String,
    /// Claim start UTC timestamp in Unix seconds.
    pub started_unix_s: Option<u64>,
    /// Last status/evidence update UTC timestamp in Unix seconds.
    pub updated_unix_s: u64,
    /// Normalized repository-relative paths owned by this task.
    pub owned_paths: Vec<String>,
    /// Read-only reference files inspected by this task.
    #[serde(default)]
    pub read_only_inputs: Vec<String>,
    /// Prerequisite `task_id`s gated by [`is_dependency_eligible`].
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Deterministic verification command required before `Done`.
    pub verification_gate_command: String,
    /// Distinct reviewer seat (must differ from `owner` on `Done` rows).
    pub reviewer_seat: Option<String>,
    /// Advisory role card.
    pub role: DevRole,
    /// Advisory framing lens.
    pub lens: DevLens,
}

/// Immutable completion receipt satisfying [`is_dependency_eligible`] (`Slices S4 & S5`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DevCompletionReceipt {
    /// Completed `task_id`.
    pub task_id: String,
    /// Attempt number (`>= 1`) that produced this receipt.
    pub attempt_number: u32,
    /// 64-hex SHA-256 digest of the verified artifact/commit snapshot.
    pub artifact_sha256: String,
    /// Exact gate command executed.
    pub gate_command: String,
    /// Process exit code (`0` required for eligibility).
    pub exit_code: i32,
    /// Reviewer seat recording qualification (cannot self-accept).
    pub reviewer_seat: String,
    /// Retained relative log/evidence path.
    pub retained_log_path: String,
}

/// Numbered request/attempt identity binding a run to an exact spec hash (`Slice S3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DevAttemptRecord {
    /// Task identifier.
    pub task_id: String,
    /// 1-based attempt number.
    pub attempt_number: u32,
    /// 64-hex SHA-256 of the task specification / queue row body.
    pub spec_sha256: String,
    /// Declared owned paths for this attempt.
    pub owned_paths: Vec<String>,
    /// Gate command bound to this attempt.
    pub gate_command: String,
    /// True if explicitly abandoned during recovery before starting a higher-numbered attempt.
    #[serde(default)]
    pub abandoned: bool,
}

/// Top-level coordinator-owned `dev-queue.json` document (`Slice S1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DevQueueFile {
    /// Schema version (must equal [`DEV_QUEUE_SCHEMA_V1`]).
    pub schema_version: u32,
    /// Configured capacity for concurrent `Claimed` lanes.
    pub max_claimed_lanes: usize,
    /// Configured capacity for concurrent `Review` lanes.
    pub max_review_lanes: usize,
    /// Staleness warning threshold in seconds (default `86_400` = 24h).
    pub staleness_threshold_seconds: u64,
    /// Task rows.
    pub items: Vec<DevQueueItem>,
    /// Immutable completion receipts.
    #[serde(default)]
    pub completed_receipts: Vec<DevCompletionReceipt>,
    /// Numbered attempt ledger.
    #[serde(default)]
    pub attempts: Vec<DevAttemptRecord>,
}

/// Exact fail-closed validator reason codes (`Slices S1, S3, S4, S5`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum DevQueueValidationError {
    /// Unsupported `schema_version`.
    UnsupportedSchemaVersion {
        /// Version found.
        actual: u32,
    },
    /// Duplicate or empty `task_id`.
    DuplicateOrEmptyTaskId {
        /// Offending `task_id`.
        task_id: String,
    },
    /// Two active (`Claimed` or `Review`) tasks declare overlapping `owned_paths`.
    OverlappingActivePaths {
        /// First active task.
        task_a: String,
        /// Second active task.
        task_b: String,
        /// Overlapping path or prefix.
        path: String,
    },
    /// Missing `owner`, `owned_paths`, or `verification_gate_command`.
    MissingRequiredField {
        /// Task identifier.
        task_id: String,
        /// Field name.
        field: &'static str,
    },
    /// `Done` row lacks a valid passing receipt, or `owner == reviewer_seat` (self-acceptance).
    InvalidDoneEvidence {
        /// Task identifier.
        task_id: String,
        /// Exact failure reason.
        reason: String,
    },
    /// Same `(task_id, attempt_number)` appears with a different spec hash, path list, or gate command.
    AttemptIdentityConflict {
        /// Task identifier.
        task_id: String,
        /// Conflicting attempt number.
        attempt_number: u32,
    },
    /// Task depends on an unknown `task_id`.
    UnknownDependency {
        /// Dependent task ID.
        task_id: String,
        /// Missing prerequisite ID.
        dependency_id: String,
    },
}

/// Outcome of checking a candidate [`DevAttemptRecord`] against existing history (`Slice S3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptCheckVerdict {
    /// Fresh `(task_id, attempt_number)` admitted.
    AdmittedFresh,
    /// Identical `(task_id, attempt_number)` body already recorded (idempotent replay).
    IdempotentReplay,
    /// Different body under the same `(task_id, attempt_number)` rejected.
    Conflict,
}

/// Advisory staleness warning emitted after `staleness_threshold_seconds` (`Slice S7`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaleTaskWarning {
    /// Stale `task_id`.
    pub task_id: String,
    /// Current owner seat.
    pub owner: String,
    /// Age since last update in seconds.
    pub age_seconds: u64,
    /// Explicit reminder that no TTL takeover occurred; successor must record a handoff first.
    pub note: String,
}

/// Unmet prerequisite diagnostic for a `Ready` task that is not yet eligible (`Slice S4 & S6`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedPrerequisiteEntry {
    /// Waiting `task_id`.
    pub task_id: String,
    /// Unsatisfied `depends_on` task IDs.
    pub unmet_dependencies: Vec<String>,
}

/// Deterministic JSON report emitted by [`review_dev_schedule`] (`Slices S2 & S6`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvisoryScheduleReviewReport {
    /// Report schema version (`"dev-schedule-review-v1"`).
    pub schema_version: String,
    /// Always `true`: recommendations never mutate `claims.json` or assign work automatically.
    pub advisory_only: bool,
    /// Active `Claimed` lane count.
    pub claimed_lanes_used: usize,
    /// Configured `max_claimed_lanes`.
    pub max_claimed_lanes: usize,
    /// Active `Review` lane count.
    pub review_lanes_used: usize,
    /// Configured `max_review_lanes`.
    pub max_review_lanes: usize,
    /// Remaining claim slots (`max_claimed_lanes.saturating_sub(claimed_lanes_used)`).
    pub available_claim_capacity: usize,
    /// All `Ready` tasks whose dependencies satisfy [`is_dependency_eligible`].
    pub eligible_ready_candidates: Vec<String>,
    /// Bounded subset of `eligible_ready_candidates` (`<= available_claim_capacity` and non-overlapping paths).
    pub recommended_advisory_claims: Vec<String>,
    /// Eligible `Ready` tasks beyond current lane/path capacity.
    pub unassigned_ready_work: Vec<String>,
    /// `Ready` tasks held back by unsatisfied dependency receipts.
    pub waiting_on_dependencies: Vec<BlockedPrerequisiteEntry>,
    /// Advisory >24h staleness warnings (never auto-reassigned).
    pub stale_warnings: Vec<StaleTaskWarning>,
    /// High-level schedule findings (`"capacity_exceeded"`, `"unassigned_work"`, `"no_ready_candidates"`).
    pub findings: Vec<String>,
}

fn is_hex64(s: &str) -> bool {
    let t = s.trim();
    t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())
}

fn normalize_rel_path(p: &str) -> String {
    p.trim().replace('\\', "/").trim_matches('/').to_string()
}

fn paths_overlap(a: &str, b: &str) -> bool {
    let na = normalize_rel_path(a);
    let nb = normalize_rel_path(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    let a_prefix = format!("{na}/");
    let b_prefix = format!("{nb}/");
    nb.starts_with(&a_prefix) || na.starts_with(&b_prefix)
}

/// Single dependency-eligibility predicate (`Slice S4`): a prerequisite is satisfied **iff** a
/// completed receipt exists with matching `task_id`, `exit_code == 0`, 64-hex `artifact_sha256`,
/// non-empty `reviewer_seat`, and non-empty `retained_log_path`.
#[must_use]
pub fn is_dependency_eligible(dep_task_id: &str, receipts: &[DevCompletionReceipt]) -> bool {
    receipts.iter().any(|r| {
        r.task_id == dep_task_id
            && r.exit_code == 0
            && is_hex64(&r.artifact_sha256)
            && !r.gate_command.trim().is_empty()
            && !r.reviewer_seat.trim().is_empty()
            && !r.retained_log_path.trim().is_empty()
    })
}

/// Evaluates attempt idempotency vs. conflict (`Slice S3`).
#[must_use]
pub fn verify_attempt_identity(
    existing: &[DevAttemptRecord],
    candidate: &DevAttemptRecord,
) -> AttemptCheckVerdict {
    for rec in existing {
        if rec.task_id == candidate.task_id && rec.attempt_number == candidate.attempt_number {
            if rec.spec_sha256.eq_ignore_ascii_case(&candidate.spec_sha256)
                && rec.owned_paths == candidate.owned_paths
                && rec.gate_command == candidate.gate_command
            {
                return AttemptCheckVerdict::IdempotentReplay;
            }
            return AttemptCheckVerdict::Conflict;
        }
    }
    AttemptCheckVerdict::AdmittedFresh
}

/// Validates a [`DevQueueFile`] fail-closed against all `PROP-DEVOPS-ADVISORY-QUEUE-01` invariants.
pub fn validate_dev_queue(queue: &DevQueueFile) -> Result<(), DevQueueValidationError> {
    if queue.schema_version != DEV_QUEUE_SCHEMA_V1 {
        return Err(DevQueueValidationError::UnsupportedSchemaVersion {
            actual: queue.schema_version,
        });
    }

    let mut seen_ids = BTreeSet::new();
    for item in &queue.items {
        let tid = item.task_id.trim();
        if tid.is_empty() || !seen_ids.insert(tid.to_string()) {
            return Err(DevQueueValidationError::DuplicateOrEmptyTaskId {
                task_id: item.task_id.clone(),
            });
        }
        if item.verification_gate_command.trim().is_empty() {
            return Err(DevQueueValidationError::MissingRequiredField {
                task_id: item.task_id.clone(),
                field: "verification_gate_command",
            });
        }
        if item.owned_paths.is_empty()
            || item
                .owned_paths
                .iter()
                .any(|p| normalize_rel_path(p).is_empty())
        {
            return Err(DevQueueValidationError::MissingRequiredField {
                task_id: item.task_id.clone(),
                field: "owned_paths",
            });
        }
        if matches!(
            item.status,
            DevTaskStatus::Claimed | DevTaskStatus::Review | DevTaskStatus::Done
        ) && item
            .owner
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            return Err(DevQueueValidationError::MissingRequiredField {
                task_id: item.task_id.clone(),
                field: "owner",
            });
        }
        if item.status == DevTaskStatus::Done {
            let owner = item.owner.as_deref().unwrap_or("").trim();
            let reviewer = item.reviewer_seat.as_deref().unwrap_or("").trim();
            if reviewer.is_empty() {
                return Err(DevQueueValidationError::InvalidDoneEvidence {
                    task_id: item.task_id.clone(),
                    reason: "Done row requires non-empty reviewer_seat".to_string(),
                });
            }
            if owner.eq_ignore_ascii_case(reviewer) {
                return Err(DevQueueValidationError::InvalidDoneEvidence {
                    task_id: item.task_id.clone(),
                    reason: format!("self-acceptance forbidden: owner '{owner}' == reviewer_seat"),
                });
            }
            if !is_dependency_eligible(&item.task_id, &queue.completed_receipts) {
                return Err(DevQueueValidationError::InvalidDoneEvidence {
                    task_id: item.task_id.clone(),
                    reason: "Done row lacks passing pinned receipt in completed_receipts"
                        .to_string(),
                });
            }
        }
    }

    for item in &queue.items {
        for dep in &item.depends_on {
            if !seen_ids.contains(dep.trim()) {
                return Err(DevQueueValidationError::UnknownDependency {
                    task_id: item.task_id.clone(),
                    dependency_id: dep.clone(),
                });
            }
        }
    }

    // Check overlapping owned_paths across concurrently active (`Claimed | Review`) tasks.
    let active: Vec<&DevQueueItem> = queue
        .items
        .iter()
        .filter(|i| matches!(i.status, DevTaskStatus::Claimed | DevTaskStatus::Review))
        .collect();
    for i in 0..active.len() {
        for j in (i + 1)..active.len() {
            for pa in &active[i].owned_paths {
                for pb in &active[j].owned_paths {
                    if paths_overlap(pa, pb) {
                        return Err(DevQueueValidationError::OverlappingActivePaths {
                            task_a: active[i].task_id.clone(),
                            task_b: active[j].task_id.clone(),
                            path: normalize_rel_path(pa),
                        });
                    }
                }
            }
        }
    }

    // Check attempt ledger for conflicting bodies under identical `(task_id, attempt_number)`.
    let mut checked_attempts: Vec<DevAttemptRecord> = Vec::with_capacity(queue.attempts.len());
    for att in &queue.attempts {
        if att.attempt_number == 0 || !is_hex64(&att.spec_sha256) {
            return Err(DevQueueValidationError::AttemptIdentityConflict {
                task_id: att.task_id.clone(),
                attempt_number: att.attempt_number,
            });
        }
        match verify_attempt_identity(&checked_attempts, att) {
            AttemptCheckVerdict::AdmittedFresh => checked_attempts.push(att.clone()),
            AttemptCheckVerdict::IdempotentReplay => {}
            AttemptCheckVerdict::Conflict => {
                return Err(DevQueueValidationError::AttemptIdentityConflict {
                    task_id: att.task_id.clone(),
                    attempt_number: att.attempt_number,
                });
            }
        }
    }

    Ok(())
}

/// Computes the deterministic advisory capacity, eligibility, and staleness report (`Slices S2–S7`).
pub fn review_dev_schedule(
    queue: &DevQueueFile,
    now_unix_s: u64,
) -> Result<AdvisoryScheduleReviewReport, DevQueueValidationError> {
    validate_dev_queue(queue)?;

    let claimed_lanes_used = queue
        .items
        .iter()
        .filter(|i| i.status == DevTaskStatus::Claimed)
        .count();
    let review_lanes_used = queue
        .items
        .iter()
        .filter(|i| i.status == DevTaskStatus::Review)
        .count();
    let available_claim_capacity = if review_lanes_used > queue.max_review_lanes {
        // Backpressure (`Slice S6`): pause new claim recommendations when review lanes overflow.
        0
    } else {
        queue.max_claimed_lanes.saturating_sub(claimed_lanes_used)
    };

    let mut active_paths: Vec<String> = queue
        .items
        .iter()
        .filter(|i| matches!(i.status, DevTaskStatus::Claimed | DevTaskStatus::Review))
        .flat_map(|i| i.owned_paths.iter().cloned())
        .collect();

    let mut eligible_ready_candidates = Vec::new();
    let mut recommended_advisory_claims = Vec::new();
    let mut unassigned_ready_work = Vec::new();
    let mut waiting_on_dependencies = Vec::new();

    for item in &queue.items {
        if item.status != DevTaskStatus::Ready {
            continue;
        }
        let unmet: Vec<String> = item
            .depends_on
            .iter()
            .filter(|dep| !is_dependency_eligible(dep, &queue.completed_receipts))
            .cloned()
            .collect();
        if !unmet.is_empty() {
            waiting_on_dependencies.push(BlockedPrerequisiteEntry {
                task_id: item.task_id.clone(),
                unmet_dependencies: unmet,
            });
            continue;
        }

        eligible_ready_candidates.push(item.task_id.clone());
        let collides_with_active_or_recommended = item
            .owned_paths
            .iter()
            .any(|cand| active_paths.iter().any(|act| paths_overlap(cand, act)));

        if recommended_advisory_claims.len() < available_claim_capacity
            && !collides_with_active_or_recommended
        {
            recommended_advisory_claims.push(item.task_id.clone());
            active_paths.extend(item.owned_paths.iter().cloned());
        } else {
            unassigned_ready_work.push(item.task_id.clone());
        }
    }

    let mut stale_warnings = Vec::new();
    for item in &queue.items {
        if matches!(item.status, DevTaskStatus::Claimed | DevTaskStatus::Review) {
            let age = now_unix_s.saturating_sub(item.updated_unix_s);
            if age > queue.staleness_threshold_seconds {
                stale_warnings.push(StaleTaskWarning {
                    task_id: item.task_id.clone(),
                    owner: item.owner.clone().unwrap_or_default(),
                    age_seconds: age,
                    note: "Advisory >24h staleness warning only: no automatic reassignment or TTL takeover; record handoff before successor claim.".to_string(),
                });
            }
        }
    }

    let mut findings = Vec::new();
    if claimed_lanes_used > queue.max_claimed_lanes || review_lanes_used > queue.max_review_lanes {
        findings.push("capacity_exceeded".to_string());
    }
    if eligible_ready_candidates.is_empty() {
        findings.push("no_ready_candidates".to_string());
    }
    if !unassigned_ready_work.is_empty() {
        findings.push("unassigned_work".to_string());
    }

    Ok(AdvisoryScheduleReviewReport {
        schema_version: ADVISORY_SCHEDULE_REPORT_SCHEMA_V1.to_string(),
        advisory_only: true,
        claimed_lanes_used,
        max_claimed_lanes: queue.max_claimed_lanes,
        review_lanes_used,
        max_review_lanes: queue.max_review_lanes,
        available_claim_capacity,
        eligible_ready_candidates,
        recommended_advisory_claims,
        unassigned_ready_work,
        waiting_on_dependencies,
        stale_warnings,
        findings,
    })
}

/// CLI entrypoint for `cargo xtask dev-schedule-review [--queue <path>] [--now-unix-s <ts>]`.
pub fn run_cli(root: &Path, args: &[String], default_now_unix_s: u64) -> Result<(), String> {
    let mut queue_path = root.join("docs/coordination/dev-queue.example.json");
    let mut now_unix_s = default_now_unix_s;
    let mut flags: BTreeMap<&str, &str> = BTreeMap::new();

    let mut idx = 0usize;
    while idx < args.len() {
        match args[idx].as_str() {
            "--queue" => {
                let val = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing path after --queue".to_string())?;
                flags.insert("--queue", val.as_str());
                idx += 2;
            }
            "--now-unix-s" => {
                let val = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing integer after --now-unix-s".to_string())?;
                flags.insert("--now-unix-s", val.as_str());
                idx += 2;
            }
            other => {
                return Err(format!(
                    "unknown dev-schedule-review flag '{other}' (expected --queue <path> or --now-unix-s <u64>)"
                ));
            }
        }
    }

    if let Some(q) = flags.get("--queue") {
        let p = Path::new(q);
        queue_path = if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        };
    }
    if let Some(ts) = flags.get("--now-unix-s") {
        now_unix_s = ts
            .parse::<u64>()
            .map_err(|e| format!("invalid --now-unix-s '{ts}': {e}"))?;
    }

    let raw = fs::read_to_string(&queue_path)
        .map_err(|e| format!("read {}: {e}", queue_path.display()))?;
    let queue: DevQueueFile =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", queue_path.display()))?;
    let report = review_dev_schedule(&queue, now_unix_s).map_err(|e| format!("{e:?}"))?;
    let pretty = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    println!("{pretty}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_example_queue() -> DevQueueFile {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/coordination/dev-queue.example.json");
        let raw = fs::read_to_string(&path).expect("read dev-queue.example.json");
        serde_json::from_str(&raw).expect("parse dev-queue.example.json")
    }

    #[test]
    fn example_dev_queue_passes_and_recommends_ready_dependent_with_pinned_receipt() {
        let q = load_example_queue();
        let report = review_dev_schedule(&q, 1_796_611_000).expect("schedule review");
        assert!(report.advisory_only);
        assert_eq!(
            report.eligible_ready_candidates,
            vec!["MC-ACHIEVEMENT-LIVE-OBSERVE-01"]
        );
        assert_eq!(
            report.recommended_advisory_claims,
            vec!["MC-ACHIEVEMENT-LIVE-OBSERVE-01"]
        );
        assert!(report.waiting_on_dependencies.is_empty());
        assert!(report.stale_warnings.is_empty());
    }

    #[test]
    fn validator_and_reviewer_reject_duplicates_overlaps_self_acceptance_conflicts_and_flag_staleness(
    ) {
        let base = load_example_queue();

        // 1. Duplicate task_id rejected.
        let mut dup = base.clone();
        dup.items.push(dup.items[0].clone());
        assert!(matches!(
            validate_dev_queue(&dup),
            Err(DevQueueValidationError::DuplicateOrEmptyTaskId { .. })
        ));

        // 2. Self-acceptance (owner == reviewer_seat on Done) rejected.
        let mut self_accept = base.clone();
        self_accept.items[0].reviewer_seat = Some("antigravity".to_string());
        assert!(matches!(
            validate_dev_queue(&self_accept),
            Err(DevQueueValidationError::InvalidDoneEvidence { .. })
        ));

        // 3. Overlapping active Claimed/Review paths rejected.
        let mut overlap = base.clone();
        overlap.items[1].status = DevTaskStatus::Claimed;
        overlap.items[1].owner = Some("claude".to_string());
        overlap.items[1].owned_paths = vec!["crates/maelstrom-platform".to_string()];
        let mut third = overlap.items[1].clone();
        third.task_id = "CONFLICT-CLAIM-02".to_string();
        third.owner = Some("codex".to_string());
        third.owned_paths = vec!["crates/maelstrom-platform/src/mcp_host.rs".to_string()];
        overlap.items.push(third);
        assert!(matches!(
            validate_dev_queue(&overlap),
            Err(DevQueueValidationError::OverlappingActivePaths { .. })
        ));

        // 4. Conflicting attempt body at identical `(task_id, attempt_number)` rejected; identical body is idempotent.
        let mut idemp = base.clone();
        idemp.attempts.push(base.attempts[0].clone());
        assert!(validate_dev_queue(&idemp).is_ok());

        let mut conflict = base.clone();
        let mut mutated_attempt = base.attempts[0].clone();
        mutated_attempt.spec_sha256 =
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string();
        conflict.attempts.push(mutated_attempt);
        assert!(matches!(
            validate_dev_queue(&conflict),
            Err(DevQueueValidationError::AttemptIdentityConflict { .. })
        ));

        // 5. Missing receipt blocks prerequisite eligibility even if time elapsed, and >24h active claim emits staleness warning without auto-reassignment.
        let mut stale_and_unmet = base;
        stale_and_unmet.items[0].status = DevTaskStatus::Claimed;
        stale_and_unmet.completed_receipts.clear();
        let report = review_dev_schedule(&stale_and_unmet, 1_796_610_000 + 90_000)
            .expect("valid claimed + waiting");
        assert!(report.eligible_ready_candidates.is_empty());
        assert_eq!(report.waiting_on_dependencies.len(), 1);
        assert_eq!(report.stale_warnings.len(), 1);
        assert_eq!(report.stale_warnings[0].task_id, "MC-ACHIEVEMENT-CORPUS-01");
    }
}
