#![forbid(unsafe_code)]
//! `repro_bundle`: 1-click "Freeze & Snapshot" repro bundler (`PROP-SOAK-01`),
//! Episode Provenance Headers & LRU quota pruner (`PROP-REPLAY-IDX-01`), and
//! LAN Trust Boundary SHA-256 artifact verification (`PROP-SEC-01`).

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.diagnostics.repro-bundle",
        inputs: &["episode-artifacts"],
        outputs: &["bundle", "eviction-list"],
        subscribes: &[crate::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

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
    let valid_hex =
        expected_sha256.len() == 64 && expected_sha256.chars().all(|c| c.is_ascii_hexdigit());
    is_local_or_lan
        && mtls_verified
        && valid_hex
        && expected_sha256.eq_ignore_ascii_case(observed_sha256)
}

/// Computes which unpinned episodes have exceeded `ttl_ms` relative to `now_ms` (`PROP-SEC-01`).
/// Pinned golden regression fixtures are never auto-purged.
pub fn select_ttl_expired_evictions(
    episodes: &[EpisodeProvenanceHeader],
    now_ms: u64,
    ttl_ms: u64,
) -> Vec<String> {
    episodes
        .iter()
        .filter(|ep| !ep.pinned_golden && now_ms.saturating_sub(ep.last_accessed_ms) > ttl_ms)
        .map(|ep| ep.episode_id.clone())
        .collect()
}

fn is_non_loopback_ipv4(token: &str) -> bool {
    let trimmed = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
    if trimmed == "127.0.0.1" {
        return false;
    }
    let mut parts = trimmed.split('.');
    let mut count = 0usize;
    for part in parts.by_ref() {
        if part.is_empty() || part.len() > 3 || part.parse::<u8>().is_err() {
            return false;
        }
        count += 1;
    }
    count == 4
}

fn looks_like_email(token: &str) -> bool {
    let trimmed =
        token.trim_matches(|c: char| matches!(c, ',' | ';' | ')' | '(' | '"' | '\'' | '<' | '>'));
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
}

fn redact_windows_user_paths(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut redactions = 0usize;
    let mut rest = input;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        let next_pos = lower
            .find("\\users\\")
            .into_iter()
            .chain(lower.find("/users/"))
            .min();
        let Some(pos) = next_pos else {
            out.push_str(rest);
            break;
        };
        let sep_len = 7; // "\users\" or "/users/"
        out.push_str(&rest[..pos + sep_len]);
        let after = &rest[pos + sep_len..];
        let seg_end = after
            .find(|c: char| {
                c == '\\' || c == '/' || c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';')
            })
            .unwrap_or(after.len());
        let user_seg = &after[..seg_end];
        if !user_seg.is_empty() && user_seg != "[REDACTED_USER]" {
            out.push_str("[REDACTED_USER]");
            redactions += 1;
        } else {
            out.push_str(user_seg);
        }
        rest = &after[seg_end..];
    }
    (out, redactions)
}

/// Pure, zero-dependency PII & secret redaction scrubber (`PROP-SEC-01`).
///
/// Redacts:
/// - Windows user profile paths (`\Users\<name>\` / `/Users/<name>/`)
/// - Bearer tokens and `key=value` secret assignments (`token=`, `api_key=`, `password=`, `secret=`)
/// - Well-known API key prefixes (`sk-`, `ghp_`, `AIza`)
/// - Email addresses (`user@domain.tld`)
/// - Non-loopback IPv4 addresses
pub fn redact_sensitive_text(input: &str) -> (String, usize) {
    let (path_scrubbed, mut count) = redact_windows_user_paths(input);
    let mut out_tokens = Vec::new();
    let mut expect_bearer_secret = false;

    for raw in path_scrubbed.split_whitespace() {
        if expect_bearer_secret {
            out_tokens.push(String::from("[REDACTED_SECRET]"));
            count += 1;
            expect_bearer_secret = false;
            continue;
        }
        if raw.eq_ignore_ascii_case("bearer") {
            out_tokens.push(String::from("Bearer"));
            expect_bearer_secret = true;
            continue;
        }
        let lower = raw.to_ascii_lowercase();
        let secret_kv_prefix = [
            "token=",
            "api_key=",
            "apikey=",
            "password=",
            "passwd=",
            "secret=",
            "authorization=",
        ]
        .iter()
        .find(|prefix| lower.starts_with(**prefix));
        if let Some(prefix) = secret_kv_prefix {
            let mut masked = String::from(&raw[..prefix.len()]);
            masked.push_str("[REDACTED_SECRET]");
            out_tokens.push(masked);
            count += 1;
            continue;
        }
        if raw.starts_with("sk-") || raw.starts_with("ghp_") || raw.starts_with("AIza") {
            out_tokens.push(String::from("[REDACTED_SECRET]"));
            count += 1;
            continue;
        }
        if looks_like_email(raw) {
            out_tokens.push(String::from("[REDACTED_EMAIL]"));
            count += 1;
            continue;
        }
        if is_non_loopback_ipv4(raw) {
            out_tokens.push(String::from("[REDACTED_IP]"));
            count += 1;
            continue;
        }
        out_tokens.push(String::from(raw));
    }

    (out_tokens.join(" "), count)
}

impl ReproBundle {
    /// Returns a redacted-by-default copy of this `ReproBundle` safe for export or persistence
    /// (`PROP-SEC-01`), along with the total number of scrubbed items.
    pub fn redacted_for_export(&self) -> (Self, usize) {
        let mut total = 0usize;
        let (game_build, n1) = redact_sensitive_text(&self.provenance.game_build);
        total += n1;
        let (lighting_regime, n2) = redact_sensitive_text(&self.provenance.lighting_regime);
        total += n2;
        let ach_hypothesis = self.ach_hypothesis.as_ref().map(|h| {
            let (s, n) = redact_sensitive_text(h);
            total += n;
            s
        });
        let audit_notes = self
            .audit_notes
            .iter()
            .map(|note| {
                let (s, n) = redact_sensitive_text(note);
                total += n;
                s
            })
            .collect();
        let mut provenance = self.provenance.clone();
        provenance.game_build = game_build;
        provenance.lighting_regime = lighting_regime;
        (
            Self {
                bundle_id: self.bundle_id.clone(),
                workspace_slug: self.workspace_slug.clone(),
                provenance,
                ach_hypothesis,
                audit_notes,
            },
            total,
        )
    }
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
        assert!(!verify_lan_artifact_policy(
            "evil.example.com",
            &sha,
            &sha,
            true
        ));
        assert!(!verify_lan_artifact_policy(
            "192.168.1.50",
            &sha,
            &sha,
            false
        ));
        assert!(!verify_lan_artifact_policy(
            "192.168.1.50",
            &sha,
            &"b".repeat(64),
            true
        ));
    }

    #[test]
    fn sec_redaction_scrubs_pii_secrets_paths_and_non_loopback_ips() {
        let raw = "user alice@example.com path C:\\Users\\aarog\\AppData\\mc.log Bearer eyJ123 api_key=xyz987 ip 192.168.1.42 local 127.0.0.1";
        let (scrubbed, count) = redact_sensitive_text(raw);
        assert!(
            count >= 5,
            "expected >=5 redactions, got {count}: {scrubbed}"
        );
        assert!(!scrubbed.contains("alice@example.com"));
        assert!(!scrubbed.contains("aarog"));
        assert!(!scrubbed.contains("eyJ123"));
        assert!(!scrubbed.contains("xyz987"));
        assert!(!scrubbed.contains("192.168.1.42"));
        assert!(scrubbed.contains("127.0.0.1"));
        assert!(scrubbed.contains("[REDACTED_EMAIL]"));
        assert!(scrubbed.contains("[REDACTED_USER]"));
        assert!(scrubbed.contains("[REDACTED_SECRET]"));
        assert!(scrubbed.contains("[REDACTED_IP]"));

        let bundle = ReproBundle {
            bundle_id: "b-1".into(),
            workspace_slug: "minecraft".into(),
            provenance: ep("ep_1", 1024, 100, false),
            ach_hypothesis: Some("token=secret_abc in C:\\Users\\bob\\run.log".into()),
            audit_notes: alloc::vec!["contact dev@example.org".into()],
        };
        let (safe, n) = bundle.redacted_for_export();
        assert_eq!(n, 3);
        assert!(safe
            .ach_hypothesis
            .as_deref()
            .unwrap_or_default()
            .contains("[REDACTED_SECRET]"));
        assert!(safe.audit_notes[0].contains("[REDACTED_EMAIL]"));
    }

    #[test]
    fn ttl_eviction_purges_expired_unpinned_and_keeps_pinned_golden() {
        let eps = alloc::vec![
            ep("golden_old", 600, 100, true),
            ep("raw_expired", 500, 200, false),
            ep("raw_fresh", 500, 950, false),
        ];
        assert_eq!(
            select_ttl_expired_evictions(&eps, 1_000, 500),
            alloc::vec!["raw_expired"]
        );
    }
}
