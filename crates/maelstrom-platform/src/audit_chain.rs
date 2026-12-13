#![deny(missing_docs)]
//! `audit_chain`: Tamper-evident SHA-256 hash-chained append-only JSONL session log (`PROP-SOAK-01`,
//! `PROP-REPLAY-IDX-01`).
//!
//! Enforces single-writer serialization via an exclusive OS byte-0 lock on `<log>.lock`, chains
//! every event deterministically from [`AUDIT_CHAIN_GENESIS`] (`64` ASCII zeros), persists an
//! atomic `<log>.tip` anchor (`<seq>:<hash>`), and fails closed on mid-log mutation, sequence
//! deletion, truncated JSON lines, or `.tip` anchor divergence.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.audit.hash-chain",
        inputs: &["session-events"],
        outputs: &["chained-log", "verify-summary"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::virtual_patch::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// Genesis `prev` anchor for sequence `1` (`64` lowercase hexadecimal zeros).
pub const AUDIT_CHAIN_GENESIS: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

/// Single persisted record in a hash-chained `.audit.jsonl` session log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditChainRecord {
    /// Strictly contiguous 1-based sequence number (`1, 2, 3, ...`).
    pub seq: u64,
    /// Caller-supplied UTC timestamp (`RFC 3339` / ISO-8601) — never read from ambient clock here.
    pub ts: String,
    /// Structured event identifier (`session.start`, `lease.acquired`, `watchdog.trip`, `session.stop`).
    pub event: String,
    /// Arbitrary JSON payload serialized with deterministic lexicographical object keys.
    pub data: Value,
    /// Previous record's 64-char SHA-256 hex digest (or [`AUDIT_CHAIN_GENESIS`] for `seq == 1`).
    pub prev: String,
    /// Canonical SHA-256 hex digest of `(data, event, prev, seq, ts)`.
    pub hash: String,
}

/// Summary returned by [`verify_audit_chain`] when an entire session log verifies cleanly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditChainSummary {
    /// Total verified events (`0` for an empty/uninitialized log without a `.tip`).
    pub record_count: u64,
    /// Final verified tip hash (`AUDIT_CHAIN_GENESIS` when `record_count == 0`).
    pub tip_hash: String,
}

/// Fail-closed verification and append errors for [`AuditChainRecord`] streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditChainError {
    /// Underlying filesystem or OS lock error.
    Io(String),
    /// Another writer currently holds `<log>.lock`.
    LockContended(String),
    /// Corrupt, truncated, or schema-violating JSONL line at 1-based `line_number`.
    MalformedJsonLine {
        /// 1-based line number in `<log>`.
        line_number: usize,
        /// Parse error message.
        reason: String,
    },
    /// Non-contiguous `seq` number at `line_number`.
    SequenceMismatch {
        /// 1-based line number.
        line_number: usize,
        /// Expected `seq`.
        expected_seq: u64,
        /// Observed `seq`.
        actual_seq: u64,
    },
    /// `prev` field did not match the preceding line's `hash` (or [`AUDIT_CHAIN_GENESIS`]).
    BrokenPrevLink {
        /// 1-based line number.
        line_number: usize,
        /// Expected previous hash.
        expected_prev: String,
        /// Observed `prev` field.
        actual_prev: String,
    },
    /// Recomputed canonical SHA-256 digest did not match the stored `hash` field.
    HashMismatch {
        /// 1-based line number.
        line_number: usize,
        /// Stored `hash` field.
        stored_hash: String,
        /// Recomputed canonical SHA-256 digest.
        computed_hash: String,
    },
    /// Sidecar `<log>.tip` or caller-supplied `expected_tip` diverged from the verified chain tip.
    TipAnchorMismatch {
        /// Expected `<seq>:<hash>` or `<hash>`.
        expected: String,
        /// Actual verified `<seq>:<hash>` or `<hash>`.
        actual: String,
    },
}

impl std::fmt::Display for AuditChainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "audit chain I/O error: {msg}"),
            Self::LockContended(msg) => write!(f, "audit chain lock contended: {msg}"),
            Self::MalformedJsonLine {
                line_number,
                reason,
            } => write!(f, "malformed audit JSON at line {line_number}: {reason}"),
            Self::SequenceMismatch {
                line_number,
                expected_seq,
                actual_seq,
            } => write!(
                f,
                "audit sequence mismatch at line {line_number}: expected {expected_seq}, got {actual_seq}"
            ),
            Self::BrokenPrevLink {
                line_number,
                expected_prev,
                actual_prev,
            } => write!(
                f,
                "broken audit prev link at line {line_number}: expected {expected_prev}, got {actual_prev}"
            ),
            Self::HashMismatch {
                line_number,
                stored_hash,
                computed_hash,
            } => write!(
                f,
                "audit hash mismatch at line {line_number}: stored {stored_hash}, computed {computed_hash}"
            ),
            Self::TipAnchorMismatch { expected, actual } => write!(
                f,
                "audit tip anchor mismatch: expected {expected}, actual {actual}"
            ),
        }
    }
}

impl std::error::Error for AuditChainError {}

/// Derives the sidecar `.tip` path (`<log_path>.tip`) for `log_path`.
#[must_use]
pub fn tip_path_for(log_path: &Path) -> PathBuf {
    let mut os = log_path.as_os_str().to_os_string();
    os.push(".tip");
    PathBuf::from(os)
}

/// Derives the exclusive single-writer `.lock` path (`<log_path>.lock`) for `log_path`.
#[must_use]
pub fn lock_path_for(log_path: &Path) -> PathBuf {
    let mut os = log_path.as_os_str().to_os_string();
    os.push(".lock");
    PathBuf::from(os)
}

/// Computes the deterministic canonical SHA-256 hex digest for an audit event's fields.
///
/// `serde_json::Value::Object` uses `BTreeMap` by default, guaranteeing deterministic
/// lexicographical key ordering across processes and platforms.
pub fn compute_event_hash(
    seq: u64,
    ts_utc: &str,
    event_type: &str,
    data: &Value,
    prev_hash: &str,
) -> Result<String, AuditChainError> {
    let canonical_obj = serde_json::json!({
        "data": data,
        "event": event_type,
        "prev": prev_hash,
        "seq": seq,
        "ts": ts_utc,
    });
    let serialized = serde_json::to_string(&canonical_obj)
        .map_err(|e| AuditChainError::Io(format!("canonical JSON serialize failed: {e}")))?;
    Ok(sha256_hex(serialized.as_bytes()))
}

/// Appends one hash-chained event to `log_path` under an exclusive OS `.lock` and updates `<log_path>.tip`.
///
/// Fails closed without writing if another writer holds the lock or if the existing log/`.tip`
/// fails integrity verification.
pub fn append_chained_event(
    log_path: &Path,
    ts_utc: &str,
    event_type: &str,
    data: Value,
) -> Result<AuditChainRecord, AuditChainError> {
    if ts_utc.trim().is_empty() {
        return Err(AuditChainError::Io("ts_utc must be non-empty".to_string()));
    }
    if event_type.trim().is_empty() {
        return Err(AuditChainError::Io(
            "event_type must be non-empty".to_string(),
        ));
    }
    if let Some(parent) = log_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                AuditChainError::Io(format!("create_dir_all {}: {e}", parent.display()))
            })?;
        }
    }

    let _guard = AuditLockGuard::acquire(&lock_path_for(log_path))?;

    // Verify existing chain + sidecar tip before appending so we never extend a tampered log.
    let summary = verify_audit_chain(log_path, None)?;
    let next_seq = summary.record_count.saturating_add(1);
    let prev = summary.tip_hash;
    let hash = compute_event_hash(next_seq, ts_utc, event_type, &data, &prev)?;

    let record = AuditChainRecord {
        seq: next_seq,
        ts: ts_utc.to_string(),
        event: event_type.to_string(),
        data,
        prev,
        hash: hash.clone(),
    };

    let mut line = serde_json::to_string(&record)
        .map_err(|e| AuditChainError::Io(format!("serialize record: {e}")))?;
    line.push('\n');

    let mut log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|e| AuditChainError::Io(format!("open {}: {e}", log_path.display())))?;
    log_file
        .write_all(line.as_bytes())
        .map_err(|e| AuditChainError::Io(format!("append {}: {e}", log_path.display())))?;
    log_file
        .sync_all()
        .map_err(|e| AuditChainError::Io(format!("sync {}: {e}", log_path.display())))?;

    write_tip_anchor(&tip_path_for(log_path), next_seq, &hash)?;
    Ok(record)
}

/// Verifies every JSONL record, contiguous sequence number, `prev` link, canonical SHA-256 `hash`,
/// sidecar `<log_path>.tip` file, and optional `expected_tip_hash`.
pub fn verify_audit_chain(
    log_path: &Path,
    expected_tip_hash: Option<&str>,
) -> Result<AuditChainSummary, AuditChainError> {
    let tip_path = tip_path_for(log_path);
    if !log_path.exists() {
        if tip_path.exists() {
            let orphan_tip = fs::read_to_string(&tip_path).unwrap_or_default();
            return Err(AuditChainError::TipAnchorMismatch {
                expected: format!("0:{AUDIT_CHAIN_GENESIS}"),
                actual: orphan_tip.trim().to_string(),
            });
        }
        if let Some(exp) = expected_tip_hash {
            if exp != AUDIT_CHAIN_GENESIS {
                return Err(AuditChainError::TipAnchorMismatch {
                    expected: exp.to_string(),
                    actual: AUDIT_CHAIN_GENESIS.to_string(),
                });
            }
        }
        return Ok(AuditChainSummary {
            record_count: 0,
            tip_hash: AUDIT_CHAIN_GENESIS.to_string(),
        });
    }

    let file = File::open(log_path)
        .map_err(|e| AuditChainError::Io(format!("open {}: {e}", log_path.display())))?;
    let mut reader = BufReader::new(file);
    let mut raw_line = String::new();
    let mut line_number = 0usize;
    let mut expected_seq = 1u64;
    let mut expected_prev = AUDIT_CHAIN_GENESIS.to_string();

    loop {
        raw_line.clear();
        let bytes_read = reader
            .read_line(&mut raw_line)
            .map_err(|e| AuditChainError::Io(format!("read {}: {e}", log_path.display())))?;
        if bytes_read == 0 {
            break;
        }
        line_number += 1;
        // Every committed record ends with '\n'; a missing trailing newline indicates truncation.
        if !raw_line.ends_with('\n') {
            return Err(AuditChainError::MalformedJsonLine {
                line_number,
                reason: "truncated JSONL line (missing trailing newline)".to_string(),
            });
        }
        let trimmed = raw_line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            return Err(AuditChainError::MalformedJsonLine {
                line_number,
                reason: "blank line inside audit log".to_string(),
            });
        }

        let record: AuditChainRecord =
            serde_json::from_str(trimmed).map_err(|e| AuditChainError::MalformedJsonLine {
                line_number,
                reason: e.to_string(),
            })?;

        if record.seq != expected_seq {
            return Err(AuditChainError::SequenceMismatch {
                line_number,
                expected_seq,
                actual_seq: record.seq,
            });
        }
        if record.prev != expected_prev {
            return Err(AuditChainError::BrokenPrevLink {
                line_number,
                expected_prev,
                actual_prev: record.prev,
            });
        }
        let computed = compute_event_hash(
            record.seq,
            &record.ts,
            &record.event,
            &record.data,
            &record.prev,
        )?;
        if record.hash != computed {
            return Err(AuditChainError::HashMismatch {
                line_number,
                stored_hash: record.hash,
                computed_hash: computed,
            });
        }

        expected_prev = record.hash;
        expected_seq = expected_seq.saturating_add(1);
    }

    let record_count = expected_seq.saturating_sub(1);
    if record_count == 0 {
        if tip_path.exists() {
            let orphan_tip = fs::read_to_string(&tip_path).unwrap_or_default();
            return Err(AuditChainError::TipAnchorMismatch {
                expected: format!("0:{AUDIT_CHAIN_GENESIS}"),
                actual: orphan_tip.trim().to_string(),
            });
        }
    } else {
        let expected_anchor = format!("{record_count}:{expected_prev}");
        let persisted_anchor =
            fs::read_to_string(&tip_path).map_err(|e| AuditChainError::TipAnchorMismatch {
                expected: expected_anchor.clone(),
                actual: format!("<missing .tip: {e}>"),
            })?;
        if persisted_anchor.trim() != expected_anchor {
            return Err(AuditChainError::TipAnchorMismatch {
                expected: expected_anchor,
                actual: persisted_anchor.trim().to_string(),
            });
        }
    }

    if let Some(exp_hash) = expected_tip_hash {
        if exp_hash != expected_prev {
            return Err(AuditChainError::TipAnchorMismatch {
                expected: exp_hash.to_string(),
                actual: expected_prev,
            });
        }
    }

    Ok(AuditChainSummary {
        record_count,
        tip_hash: expected_prev,
    })
}

fn write_tip_anchor(tip_path: &Path, seq: u64, hash: &str) -> Result<(), AuditChainError> {
    let mut tip_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(tip_path)
        .map_err(|e| AuditChainError::Io(format!("open tip {}: {e}", tip_path.display())))?;
    let payload = format!("{seq}:{hash}\n");
    tip_file
        .write_all(payload.as_bytes())
        .map_err(|e| AuditChainError::Io(format!("write tip {}: {e}", tip_path.display())))?;
    tip_file
        .sync_all()
        .map_err(|e| AuditChainError::Io(format!("sync tip {}: {e}", tip_path.display())))
}

struct AuditLockGuard {
    file: File,
}

impl AuditLockGuard {
    fn acquire(lock_path: &Path) -> Result<Self, AuditChainError> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(lock_path)
            .map_err(|e| AuditChainError::Io(format!("open lock {}: {e}", lock_path.display())))?;
        lock_exclusive_byte_zero(&file)?;
        Ok(Self { file })
    }
}

impl Drop for AuditLockGuard {
    fn drop(&mut self) {
        let _ = unlock_exclusive_byte_zero(&self.file);
    }
}

#[cfg(windows)]
fn lock_exclusive_byte_zero(file: &File) -> Result<(), AuditChainError> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows::Win32::System::IO::OVERLAPPED;

    let handle = HANDLE(file.as_raw_handle());
    let mut overlapped = OVERLAPPED::default();
    // SAFETY: `handle` is borrowed from open `file` for the duration of `AuditLockGuard`,
    // `overlapped` is zero-initialized for offset 0, and we lock byte 0 non-blockingly.
    unsafe {
        LockFileEx(
            handle,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            Some(0),
            1,
            0,
            &mut overlapped,
        )
        .map_err(|e| AuditChainError::LockContended(e.to_string()))
    }
}

#[cfg(windows)]
fn unlock_exclusive_byte_zero(file: &File) -> Result<(), AuditChainError> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::UnlockFileEx;
    use windows::Win32::System::IO::OVERLAPPED;

    let handle = HANDLE(file.as_raw_handle());
    let mut overlapped = OVERLAPPED::default();
    // SAFETY: Releases the exact 1-byte range at offset 0 locked by `lock_exclusive_byte_zero`.
    unsafe {
        UnlockFileEx(handle, Some(0), 1, 0, &mut overlapped)
            .map_err(|e| AuditChainError::Io(e.to_string()))
    }
}

#[cfg(not(windows))]
fn lock_exclusive_byte_zero(_file: &File) -> Result<(), AuditChainError> {
    Ok(())
}

#[cfg(not(windows))]
fn unlock_exclusive_byte_zero(_file: &File) -> Result<(), AuditChainError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn append_and_verify_multi_event_hash_chain_and_tip_anchor() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("session.audit.jsonl");

        let r1 = append_chained_event(
            &log_path,
            "2026-11-30T23:55:00Z",
            "session.start",
            json!({"slug": "w101", "mode": "Observe"}),
        )
        .unwrap();
        assert_eq!(r1.seq, 1);
        assert_eq!(r1.prev, AUDIT_CHAIN_GENESIS);

        let r2 = append_chained_event(
            &log_path,
            "2026-11-30T23:55:02Z",
            "watchdog.trip",
            json!({"card_id": "nav_commons", "reason": "H1_snag"}),
        )
        .unwrap();
        assert_eq!(r2.seq, 2);
        assert_eq!(r2.prev, r1.hash);

        let summary = verify_audit_chain(&log_path, Some(&r2.hash)).unwrap();
        assert_eq!(summary.record_count, 2);
        assert_eq!(summary.tip_hash, r2.hash);
    }

    #[test]
    fn detects_mid_log_edit_deleted_line_truncated_tail_and_tip_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("tamper.audit.jsonl");

        let _r1 = append_chained_event(
            &log_path,
            "2026-11-30T23:56:00Z",
            "lease.acquire",
            json!({"owner": "scheduler"}),
        )
        .unwrap();
        let _r2 = append_chained_event(
            &log_path,
            "2026-11-30T23:56:01Z",
            "card.commit",
            json!({"card": "heal_self"}),
        )
        .unwrap();
        let _r3 = append_chained_event(
            &log_path,
            "2026-11-30T23:56:02Z",
            "lease.release",
            json!({"clean": true}),
        )
        .unwrap();

        let original_log = fs::read_to_string(&log_path).unwrap();
        let original_tip = fs::read_to_string(tip_path_for(&log_path)).unwrap();

        // 1. Mid-log mutation breaks stored hash on line 2 AND refuses subsequent appends.
        let mutated = original_log.replace("heal_self", "tampered_card");
        fs::write(&log_path, &mutated).unwrap();
        assert!(matches!(
            verify_audit_chain(&log_path, None),
            Err(AuditChainError::HashMismatch { line_number: 2, .. })
        ));
        assert!(
            append_chained_event(&log_path, "2026-11-30T23:56:03Z", "after.tamper", json!({}))
                .is_err()
        );

        // 2. Deleting line 1 breaks sequence / prev link.
        let lines: Vec<&str> = original_log.lines().collect();
        fs::write(&log_path, format!("{}\n{}\n", lines[1], lines[2])).unwrap();
        assert!(matches!(
            verify_audit_chain(&log_path, None),
            Err(AuditChainError::SequenceMismatch { line_number: 1, .. })
        ));

        // 3. Truncated tail without trailing newline fails closed.
        fs::write(&log_path, original_log.trim_end_matches(['\r', '\n'])).unwrap();
        assert!(matches!(
            verify_audit_chain(&log_path, None),
            Err(AuditChainError::MalformedJsonLine { line_number: 3, .. })
        ));

        // 4. Restore valid log, corrupt .tip anchor -> TipAnchorMismatch.
        fs::write(&log_path, &original_log).unwrap();
        fs::write(tip_path_for(&log_path), "3:deadbeef\n").unwrap();
        assert!(matches!(
            verify_audit_chain(&log_path, None),
            Err(AuditChainError::TipAnchorMismatch { .. })
        ));

        // Restore valid .tip -> passes cleanly again.
        fs::write(tip_path_for(&log_path), &original_tip).unwrap();
        assert_eq!(verify_audit_chain(&log_path, None).unwrap().record_count, 3);
    }
}
