//! `session_lifecycle`: Out-of-game `SessionAnchor` disambiguation (`PROP-LIFECYCLE-01`)
//! and GPU/VRAM `ResourceGovernor` (`PROP-QOS-GOV-01`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.session.lifecycle-qos",
        inputs: &["client-fault", "gpu-stats"],
        outputs: &["session-anchor", "qos-decision"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance, maelstrom_core::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

use serde::{Deserialize, Serialize};

/// Stable multi-instance session identity replacing fragile process-name matching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionAnchor {
    pub pid: u32,
    pub hwnd: u64,
    pub exe_hash: String,
    pub profile_tag: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientFault {
    HungWindow,
    WerFaultCrash,
    HwndRecreated { new_hwnd: u64 },
    LauncherHandoff { child_pid: u32 },
}

impl SessionAnchor {
    /// Applies an out-of-game lifecycle event cleanly without losing `profile_tag`.
    pub fn apply_lifecycle_event(&mut self, fault: ClientFault) {
        match fault {
            ClientFault::HwndRecreated { new_hwnd } => {
                self.hwnd = new_hwnd;
            }
            ClientFault::LauncherHandoff { child_pid } => {
                self.pid = child_pid;
            }
            ClientFault::HungWindow | ClientFault::WerFaultCrash => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QosDecision {
    Nominal,
    ThrottleBackgroundPerception,
    OffloadVlmToLan,
}

/// Hardware contention & GPU/VRAM QoS governor (`PROP-QOS-GOV-01`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResourceGovernor {
    pub gpu_offload_threshold_pct: f64,
    pub min_vram_headroom_mb: u64,
}

impl Default for ResourceGovernor {
    fn default() -> Self {
        Self {
            gpu_offload_threshold_pct: 85.0,
            min_vram_headroom_mb: 1024,
        }
    }
}

impl ResourceGovernor {
    pub fn evaluate(&self, gpu_util_pct: f64, free_vram_mb: u64) -> QosDecision {
        if gpu_util_pct >= self.gpu_offload_threshold_pct
            || free_vram_mb < self.min_vram_headroom_mb
        {
            QosDecision::OffloadVlmToLan
        } else if gpu_util_pct >= (self.gpu_offload_threshold_pct - 10.0) {
            QosDecision::ThrottleBackgroundPerception
        } else {
            QosDecision::Nominal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_anchor_and_qos_governor_handle_handoffs_and_pressure() {
        let mut anchor = SessionAnchor {
            pid: 100,
            hwnd: 0x1234,
            exe_hash: "sha256:abc".into(),
            profile_tag: "acct-main".into(),
        };
        anchor.apply_lifecycle_event(ClientFault::LauncherHandoff { child_pid: 204 });
        anchor.apply_lifecycle_event(ClientFault::HwndRecreated { new_hwnd: 0x5678 });
        assert_eq!(anchor.pid, 204);
        assert_eq!(anchor.hwnd, 0x5678);
        assert_eq!(anchor.profile_tag, "acct-main");

        let gov = ResourceGovernor::default();
        assert_eq!(gov.evaluate(45.0, 6000), QosDecision::Nominal);
        assert_eq!(
            gov.evaluate(78.0, 4000),
            QosDecision::ThrottleBackgroundPerception
        );
        assert_eq!(gov.evaluate(90.0, 4000), QosDecision::OffloadVlmToLan);
        assert_eq!(gov.evaluate(50.0, 512), QosDecision::OffloadVlmToLan);
    }
}
