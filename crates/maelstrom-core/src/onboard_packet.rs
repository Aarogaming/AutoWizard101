#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `onboard_packet`: Self-contained `AttachPacket`, run profiles, approval packet, and
//! terminal session report contracts for universal 1-command onboarding (`PROP-ONBOARD-ATTACH-01`,
//! absorbing `PROP-PACKET-ONBOARD-01` and `PROP-UX-ONBOARD-01`).
//!
//! Enforces strict orthogonality between input permission (`Observe` = zero OS input vs `Play` =
//! explicit lease-bound actuation) and run profile (`DryRun | GuardedImpl | PromotionWave`),
//! and guarantees every onboarding session terminates in an unambiguous [`OnboardTerminalDisposition`]
//! (`Complete | HardBlock | Cancelled`).

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.onboard.packet-contracts",
        inputs: &["attach-packet-text"],
        outputs: &["validated-packet", "session-report"],
        subscribes: &[crate::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Input permission requested for an onboarding session (`Observe` default = zero OS input).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnboardPermissionMode {
    /// Read-only capture, sensor evaluation, and trace recording (zero OS input, no lease needed).
    #[default]
    Observe,
    /// Bounded actuation permitted only when a pinned `game_build_fingerprint` and `OsGameInputLease` hold.
    Play,
}

impl OnboardPermissionMode {
    /// Parses `"Observe"` or `"Play"` case-insensitively, failing closed on unknown tokens.
    pub fn parse_str(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "observe" => Ok(Self::Observe),
            "play" => Ok(Self::Play),
            other => Err(format!(
                "unsupported onboard mode '{other}' (expected Observe or Play)"
            )),
        }
    }
}

/// Execution profile controlling preflight strictness and promotion eligibility.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnboardRunProfile {
    /// Offline or passive observation validation; missing live window does not hard-block `Observe`.
    #[default]
    DryRun,
    /// Requires resolved target process/window and clean sensor/ROI validation.
    GuardedImpl,
    /// Requires live-qualification-ready manifest (`game_build_fingerprint != "auto"`) and approval gate.
    PromotionWave,
}

impl OnboardRunProfile {
    /// Parses `"dry_run"`, `"guarded_impl"`, or `"promotion_wave"`, failing closed on unknown tokens.
    pub fn parse_str(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dry_run" | "dry-run" => Ok(Self::DryRun),
            "guarded_impl" | "guarded-impl" => Ok(Self::GuardedImpl),
            "promotion_wave" | "promotion-wave" => Ok(Self::PromotionWave),
            other => Err(format!(
                "unsupported onboard profile '{other}' (expected dry_run, guarded_impl, or promotion_wave)"
            )),
        }
    }
}

/// Unambiguous lifecycle/terminal state of an onboarding session (`PROP-GOV-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnboardTerminalDisposition {
    /// Session is actively attached/observing and has not yet run `onboard-stop`.
    InProgress,
    /// Session completed all requested profile gates and passed `cleanup-verify`.
    Complete,
    /// Session halted fail-closed on an identity, lease, manifest, or cleanup violation.
    HardBlock,
    /// Session was explicitly cancelled by the operator and cleaned up safely.
    Cancelled,
}

/// Self-contained descriptor driving the single `onboard-start -> status -> stop` command chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachPacket {
    /// Target workspace slug under `games/<slug>/` (`"minecraft"`, `"w101"`).
    pub slug: String,
    /// Optional explicit Win32 `HWND` (`None` falls back to process-image enumeration, never title guess).
    #[serde(default)]
    pub hwnd: Option<u64>,
    /// Optional target executable basename (`"WizardGraphicalClient.exe"`, `"Minecraft.Windows.exe"`).
    #[serde(default)]
    pub process_name: Option<String>,
    /// Input permission (`Observe` by default).
    #[serde(default)]
    pub mode: OnboardPermissionMode,
    /// Run profile (`dry_run` by default).
    #[serde(default)]
    pub profile: OnboardRunProfile,
    /// Optional path to read/write synchronized demo recording JSON/JSONL.
    #[serde(default)]
    pub record_path: Option<String>,
    /// Optional pinned build fingerprint override checked against `manifest.json`.
    #[serde(default)]
    pub expected_build_fingerprint: Option<String>,
    /// Optional pinned executable SHA-256 hex digest checked against `WindowsClientProcessProbe`.
    #[serde(default)]
    pub expected_image_sha256: Option<String>,
}

impl AttachPacket {
    /// Creates a minimal `Observe` + `DryRun` packet for `slug`.
    #[must_use]
    pub fn observe_dry_run(slug: impl Into<String>) -> Self {
        Self {
            slug: slug.into(),
            hwnd: None,
            process_name: None,
            mode: OnboardPermissionMode::Observe,
            profile: OnboardRunProfile::DryRun,
            record_path: None,
            expected_build_fingerprint: None,
            expected_image_sha256: None,
        }
    }

    /// Validates slug safety, optional process/record strings, and non-zero `hwnd` if provided.
    pub fn validate(&self) -> Result<(), String> {
        let slug = self.slug.trim();
        if slug.is_empty()
            || slug != self.slug
            || slug.contains("..")
            || slug.contains('/')
            || slug.contains('\\')
            || slug.contains(':')
        {
            return Err(format!("invalid workspace slug '{}'", self.slug));
        }
        if self.hwnd == Some(0) {
            return Err("AttachPacket.hwnd cannot be 0 (omit or pass a valid HWND)".to_string());
        }
        if let Some(ref proc_name) = self.process_name {
            let trimmed = proc_name.trim();
            if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
                return Err(format!(
                    "AttachPacket.process_name must be a bare executable name, got '{proc_name}'"
                ));
            }
        }
        if let Some(ref rec) = self.record_path {
            if rec.trim().is_empty() || rec.contains("..") {
                return Err("AttachPacket.record_path cannot be blank or traverse '..'".to_string());
            }
        }
        Ok(())
    }
}

/// Explicit human approval gate required before promoting any `CandidatePatchSet` hunks (`Workbench` fold).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnboardApprovalPacket {
    /// Non-empty human reviewer / operator identifier.
    pub reviewer_id: String,
    /// Expected 64-hex SHA-256 `patch_set_digest` from `CandidatePatchSet`.
    pub patch_set_digest: String,
    /// Explicit zero-based hunk indices approved for materialization.
    pub approved_hunk_indices: Vec<usize>,
    /// Whether offline replay / `replay_scorecard` passed on the candidate pack.
    pub replay_scorecard_passed: bool,
    /// Whether `cleanup-verify` confirmed no leaked lease or held keys.
    pub cleanup_verified: bool,
}

impl OnboardApprovalPacket {
    /// Fails closed unless reviewer identity, digest match, replay verification, and cleanup hold.
    pub fn validate_for_promotion(&self, expected_patch_set_digest: &str) -> Result<(), String> {
        if self.reviewer_id.trim().is_empty() {
            return Err("reviewer_id must be non-empty".to_string());
        }
        if self.patch_set_digest != expected_patch_set_digest {
            return Err(format!(
                "approval patch_set_digest '{}' != staged '{}'",
                self.patch_set_digest, expected_patch_set_digest
            ));
        }
        if self.approved_hunk_indices.is_empty() {
            return Err("approved_hunk_indices must select at least one hunk".to_string());
        }
        if !self.replay_scorecard_passed {
            return Err(
                "cannot promote Candidate hunks without replay_scorecard_passed=true".to_string(),
            );
        }
        if !self.cleanup_verified {
            return Err("cannot promote Candidate hunks without cleanup_verified=true".to_string());
        }
        Ok(())
    }
}

/// Unified report emitted by `onboard-start`, `onboard-status`, and `onboard-stop`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnboardSessionReport {
    /// Target workspace slug.
    pub slug: String,
    /// Permission mode (`Observe` or `Play`).
    pub mode: OnboardPermissionMode,
    /// Run profile (`dry_run`, `guarded_impl`, or `promotion_wave`).
    pub profile: OnboardRunProfile,
    /// Current or terminal disposition (`in_progress`, `complete`, `hard_block`, `cancelled`).
    pub disposition: OnboardTerminalDisposition,
    /// Resolved target `HWND` if attached.
    pub resolved_hwnd: Option<u64>,
    /// Resolved target PID if sampled.
    pub resolved_pid: Option<u32>,
    /// Manifest `game_build_fingerprint` observed.
    pub build_fingerprint: Option<String>,
    /// Whether `AdapterManifest::validate_live_qualification_ready()` passed.
    pub live_ready: bool,
    /// Whether a live WGC capture session was opened.
    pub wgc_capture_opened: bool,
    /// Number of valid ROIs parsed from `hud-calib.json` (`0` if file absent).
    pub hud_roi_count: usize,
    /// Number of `provides_data` sensors declared on `manifest.json`.
    pub sensor_health_count: usize,
    /// Number of Candidate bindings discovered if a demo trace was supplied.
    pub candidate_bindings: usize,
    /// Observed entity names missing from the compiled knowledge index.
    pub unbound_entities: Vec<String>,
    /// SHA-256 `patch_set_digest` of staged `CandidatePatchSet` if autofill ran.
    pub autofill_patch_set_digest: Option<String>,
    /// Candidate action pairs the demonstration trace repeats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeated_sequences: Vec<crate::classic_ml::MinedSkillRule>,
    /// Whether `cleanup-verify` confirmed no leaked lease or recovery latch.
    pub cleanup_verified: bool,
    /// Latest hash-chained session audit tip (`<data_root>/onboard.audit.jsonl`).
    pub audit_tip_hash: Option<String>,
    /// Exact fail-closed reason when `disposition == HardBlock`.
    pub block_reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attach_and_approval_packets_enforce_fail_closed_invariants() {
        let mut pkt = AttachPacket::observe_dry_run("minecraft");
        assert!(pkt.validate().is_ok());

        pkt.slug = "../escape".to_string();
        assert!(pkt.validate().is_err());

        pkt.slug = "minecraft".to_string();
        pkt.hwnd = Some(0);
        assert!(pkt.validate().is_err());

        let approval = OnboardApprovalPacket {
            reviewer_id: "owner".to_string(),
            patch_set_digest: "abc123".to_string(),
            approved_hunk_indices: alloc::vec![0],
            replay_scorecard_passed: false,
            cleanup_verified: true,
        };
        assert!(approval.validate_for_promotion("abc123").is_err());
    }
}
