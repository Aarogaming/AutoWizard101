//! `telemetry_oracle`: Opt-in read-only engine reflection & AOB candidate
//! stability tracking (`PROP-MEM-AUTO-01`), strictly gated off by default
//! and hard-blocked on anti-cheat-flagged targets.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.telemetry.engine-reflection",
        inputs: &["memory-policy"],
        outputs: &["source-choice"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemoryTelemetryPolicy {
    /// Default false (UI-only). Must be explicitly enabled per authorized sandbox workspace.
    pub allow_memory_telemetry: bool,
    pub anti_cheat_detected: bool,
    pub read_only_only: bool,
}

impl MemoryTelemetryPolicy {
    pub fn is_permitted(&self) -> bool {
        self.allow_memory_telemetry && !self.anti_cheat_detected && self.read_only_only
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TelemetrySourceActive {
    MemoryOracle,
    VisionFallback,
}

/// Tracks a candidate AOB binding across fresh game launches (requires 2+ launches to verify).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AobSignatureCandidate {
    pub slot_name: String,
    pub aob_pattern: String,
    pub fresh_launch_matches: u32,
}

impl AobSignatureCandidate {
    pub fn record_launch_match(&mut self, matched: bool) {
        if matched {
            self.fresh_launch_matches += 1;
        } else {
            self.fresh_launch_matches = 0;
        }
    }

    pub fn is_verified(&self) -> bool {
        self.fresh_launch_matches >= 2
    }

    pub fn active_source(
        &self,
        policy: &MemoryTelemetryPolicy,
        sig_hit: bool,
    ) -> TelemetrySourceActive {
        if policy.is_permitted() && self.is_verified() && sig_hit {
            TelemetrySourceActive::MemoryOracle
        } else {
            TelemetrySourceActive::VisionFallback
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_oracle_defaults_off_rejects_anticheat_and_falls_back_to_vision() {
        let default_policy = MemoryTelemetryPolicy::default();
        assert!(!default_policy.is_permitted());

        let ac_policy = MemoryTelemetryPolicy {
            allow_memory_telemetry: true,
            anti_cheat_detected: true,
            read_only_only: true,
        };
        assert!(!ac_policy.is_permitted());

        let ok_policy = MemoryTelemetryPolicy {
            allow_memory_telemetry: true,
            anti_cheat_detected: false,
            read_only_only: true,
        };
        let mut cand = AobSignatureCandidate {
            slot_name: "vital_primary".into(),
            aob_pattern: "48 8B 05 ?? ?? ?? ??".into(),
            fresh_launch_matches: 0,
        };
        // 1 launch is not enough -> VisionFallback
        cand.record_launch_match(true);
        assert_eq!(
            cand.active_source(&ok_policy, true),
            TelemetrySourceActive::VisionFallback
        );
        // 2nd fresh launch verifies -> MemoryOracle
        cand.record_launch_match(true);
        assert_eq!(
            cand.active_source(&ok_policy, true),
            TelemetrySourceActive::MemoryOracle
        );
        // Patch/sig miss falls back gracefully to VisionFallback
        assert_eq!(
            cand.active_source(&ok_policy, false),
            TelemetrySourceActive::VisionFallback
        );
    }
}
