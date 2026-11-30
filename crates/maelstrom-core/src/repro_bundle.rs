#![forbid(unsafe_code)]
//! `repro_bundle`: 1-click "Freeze & Snapshot" repro bundler (`PROP-SOAK-01`),
//! Episode Provenance Headers & LRU quota pruner (`PROP-REPLAY-IDX-01`), and
//! LAN Trust Boundary SHA-256 artifact verification (`PROP-SEC-01`).

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EpisodeOutcome {
    Success,
    Snag,
    UiMiss,
    HumanOverride,
}

/// Provenance header attached to every saved episode / MCAP slice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpisodeProvenanceHeader {
    pub episode_id: String,
    pub pack_version: String,
    pub game_build: String,
    pub lighting_regime: String,
    pub p99_latency_ms: f64,
    pub outcome: EpisodeOutcome,
    pub bytes: u64,
    pub last_accessed_ms: u64,
    pub pinned_golden: bool,
}

/// 1-click "Freeze & Snapshot" offline regression bundle (`PROP-SOAK-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReproBundle {
    pub bundle_id: String,
    pub workspace_slug: String,
    pub provenance: EpisodeProvenanceHeader,
    pub ach_hypothesis: Option<String>,
    pub audit_notes: Vec<String>,
}

/// Computes which unpinned episodes should be evicted (LRU) to stay under `max_bytes`.
/// Pinned golden 3-second regression fixtures are never evicted.
pub fn select_lru_evictions(episodes: &[EpisodeProvenanceHeader], max_bytes: u64) -> Vec<String> {
    let total: u64 = episodes.iter().map(|e| e.bytes).sum();
    if total <= max_bytes {
        return Vec::new();
    }
    let mut unpinned: Vec<&EpisodeProvenanceHeader> =
        episodes.iter().filter(|e| !e.pinned_golden).collect();
    unpinned.sort_by_key(|e| e.last_accessed_ms);

    let mut remaining = total;
    let mut evict = Vec::new();
    for ep in unpinned {
        if remaining <= max_bytes {
            break;
        }
        remaining = remaining.saturating_sub(ep.bytes);
        evict.push(ep.episode_id.clone());
    }
    evict
}

/// Verifies a LAN-fetched artifact (`.wasm` or `.onnx`) matches an allowlisted 64-hex SHA-256
/// digest and was fetched from a loopback or explicit private-LAN host (`PROP-SEC-01`).
pub fn verify_lan_artifact_policy(
    source_host: &str,
    expected_sha256: &str,
    observed_sha256: &str,
    mtls_verified: bool,
) -> bool {
    let is_local_or_lan = source_host == "127.0.0.1"
        || source_host == "localhost"
        || source_host.starts_with("192.168.")
        || source_host.starts_with("10.");
    let valid_hex = expected_sha256.len() == 64
        && expected_sha256.chars().all(|c| c.is_ascii_hexdigit());
    is_local_or_lan
        && mtls_verified
        && valid_hex
        && expected_sha256.eq_ignore_ascii_case(observed_sha256)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(id: &str, bytes: u64, ts: u64, pinned: bool) -> EpisodeProvenanceHeader {
        EpisodeProvenanceHeader {
            episode_id: id.into(),
            pack_version: "0.1.0".into(),
            game_build: "1.21".into(),
            lighting_regime: "day".into(),
            p99_latency_ms: 28.0,
            outcome: EpisodeOutcome::Snag,
            bytes,
            last_accessed_ms: ts,
            pinned_golden: pinned,
        }
    }

    #[test]
    fn lru_pruner_preserves_pinned_golden_slices_and_evicts_oldest() {
        let eps = alloc::vec![
            ep("golden_1", 600, 10, true),
            ep("old_raw", 500, 20, false),
            ep("new_raw", 500, 90, false),
        ];
        // Total = 1600, max = 1100 -> must evict old_raw only, never golden_1
        assert_eq!(select_lru_evictions(&eps, 1100), alloc::vec!["old_raw"]);
    }

    #[test]
    fn lan_trust_boundary_rejects_unauthenticated_or_mismatched_artifacts() {
        let sha = "a".repeat(64);
        assert!(verify_lan_artifact_policy("192.168.1.50", &sha, &sha, true));
        assert!(!verify_lan_artifact_policy("evil.example.com", &sha, &sha, true));
        assert!(!verify_lan_artifact_policy("192.168.1.50", &sha, &sha, false));
        assert!(!verify_lan_artifact_policy("192.168.1.50", &sha, &"b".repeat(64), true));
    }
}
