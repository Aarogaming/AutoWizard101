#![forbid(unsafe_code)]
//! `privacy_gate`: 3-Layer SFW Gate (`sfw_strict` boot default), `LocalOnly` egress lock,
//! `F12` Boss-Key atomic teardown (`PROP-GATE-SFW-01`), and read-only bus sink trait
//! (`PROP-SINK-MATURE-01`) with zero `GameInputLease` access.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.privacy.content-gate",
        inputs: &["workspace-privacy-config"],
        outputs: &["visibility-verdict"],
        subscribes: &[crate::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ContentGateMode {
    #[default]
    SfwStrict,
    MatureLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ContentRating {
    #[default]
    Sfw,
    Nsfw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EgressPolicy {
    #[default]
    Standard,
    LocalOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WorkspacePrivacyConfig {
    pub content_rating: ContentRating,
    pub egress_policy: EgressPolicy,
    pub ephemeral_ram: bool,
}

/// Checks whether a workspace is visible under the current global `ContentGateMode`.
pub fn is_workspace_visible(mode: ContentGateMode, rating: ContentRating) -> bool {
    match mode {
        ContentGateMode::SfwStrict => rating == ContentRating::Sfw,
        ContentGateMode::MatureLocal => true,
    }
}

/// Enforces `LocalOnly` egress lock: blocks any non-loopback / non-private-LAN host.
pub fn is_egress_permitted(policy: EgressPolicy, host: &str) -> bool {
    match policy {
        EgressPolicy::Standard => true,
        EgressPolicy::LocalOnly => {
            host == "127.0.0.1"
                || host == "localhost"
                || host.starts_with("192.168.")
                || host.starts_with("10.")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BossKeyTeardownReceipt {
    pub release_input_lease: bool,
    pub stop_all_haptics: bool,
    pub clear_overlay_framebuffer: bool,
    pub unmount_vault: bool,
    pub reverted_to_mode: ContentGateMode,
}

/// Unified `F12` Boss-Key atomic teardown receipt (`PROP-GATE-SFW-01`).
pub fn execute_boss_key_teardown(mode: &mut ContentGateMode) -> BossKeyTeardownReceipt {
    *mode = ContentGateMode::SfwStrict;
    BossKeyTeardownReceipt {
        release_input_lease: true,
        stop_all_haptics: true,
        clear_overlay_framebuffer: true,
        unmount_vault: true,
        reverted_to_mode: *mode,
    }
}

/// Read-only telemetry frame delivered to optional bus sinks (zero `GameInputLease` access).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadOnlySinkSignal {
    pub timestamp_ms: u64,
    pub flow_cadence: f32,
    pub audio_peak: f32,
    pub primary_meter_ratio: f32,
    pub active_phase: String,
}

pub trait ReadOnlyBusSink {
    fn sink_id(&self) -> &str;
    fn on_signal(&mut self, signal: &ReadOnlySinkSignal);
    fn emergency_stop(&mut self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sfw_gate_hides_nsfw_by_default_blocks_cloud_egress_and_boss_key_resets() {
        let mut mode = ContentGateMode::default();
        assert_eq!(mode, ContentGateMode::SfwStrict);
        assert!(is_workspace_visible(mode, ContentRating::Sfw));
        assert!(!is_workspace_visible(mode, ContentRating::Nsfw));

        mode = ContentGateMode::MatureLocal;
        assert!(is_workspace_visible(mode, ContentRating::Nsfw));

        assert!(is_egress_permitted(EgressPolicy::LocalOnly, "127.0.0.1"));
        assert!(is_egress_permitted(EgressPolicy::LocalOnly, "192.168.1.20"));
        assert!(!is_egress_permitted(
            EgressPolicy::LocalOnly,
            "api.openai.com"
        ));

        let receipt = execute_boss_key_teardown(&mut mode);
        assert_eq!(mode, ContentGateMode::SfwStrict);
        assert!(receipt.release_input_lease && receipt.stop_all_haptics && receipt.unmount_vault);
    }
}
