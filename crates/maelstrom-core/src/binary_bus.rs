//! `binary_bus`: Lane 2 zero-copy binary serialization (`rkyv`) for sidecar
//! & offline replay packets (`PROP-M2M-BUS-01`).

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.telemetry.binary-codec",
        inputs: &["telemetry-packet"],
        outputs: &["archived-bytes"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use rkyv::{Archive, Deserialize, Serialize};

#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SidecarTelemetryPacket {
    pub schema_version: u32,
    pub timestamp_ms: u64,
    pub workspace_slug: String,
    pub drive_mode: String,
    pub primary_meter: f32,
    pub state_hash: u64,
}

impl SidecarTelemetryPacket {
    pub fn to_rkyv_bytes(&self) -> Result<rkyv::util::AlignedVec, String> {
        rkyv::to_bytes::<rkyv::rancor::Error>(self).map_err(|e| format!("rkyv serialize: {e}"))
    }

    pub fn access_archived(bytes: &[u8]) -> Result<&ArchivedSidecarTelemetryPacket, String> {
        rkyv::access::<ArchivedSidecarTelemetryPacket, rkyv::rancor::Error>(bytes)
            .map_err(|e| format!("rkyv validate: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rkyv_sidecar_packet_zero_copy_roundtrip() {
        let pkt = SidecarTelemetryPacket {
            schema_version: 1,
            timestamp_ms: 42_000,
            workspace_slug: "minecraft".into(),
            drive_mode: "Go".into(),
            primary_meter: 0.85,
            state_hash: 0xDEAD_BEEF_CAFE_BABE,
        };
        let bytes = pkt.to_rkyv_bytes().expect("rkyv serialize");
        let archived = SidecarTelemetryPacket::access_archived(&bytes).expect("zero-copy access");
        assert_eq!(archived.schema_version, 1);
        assert_eq!(archived.workspace_slug.as_str(), "minecraft");
        assert_eq!(archived.state_hash, 0xDEAD_BEEF_CAFE_BABE);
    }
}
