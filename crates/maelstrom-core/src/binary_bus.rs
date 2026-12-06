//! `binary_bus`: Lane 2 zero-copy binary serialization (`rkyv`) for sidecar
//! & offline replay packets (`PROP-M2M-BUS-01`).

use crate::data_service::{Capability, CapabilityProvider, ModuleRegistry};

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

/// Contract of `core.telemetry.binary-codec`: archive a packet, then validate and re-read it.
/// Offline and in-memory only; nothing is written to disk or a transport.
pub struct RoundTripPacket;

/// What a validated round trip reports.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundTripReport {
    /// Size of the archived byte image.
    pub archived_len: usize,
    /// Packet fields read back through the validating zero-copy access.
    pub packet: SidecarTelemetryPacket,
}

impl Capability for RoundTripPacket {
    const ID: &'static str = "core.telemetry.binary-codec";
    type Request<'a> = &'a SidecarTelemetryPacket;
    type Response = Result<RoundTripReport, String>;
}

/// Answers [`RoundTripPacket`]; fails closed when serialisation or validation fails.
pub struct BinaryCodec;

impl CapabilityProvider<RoundTripPacket> for BinaryCodec {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, packet: &SidecarTelemetryPacket) -> Result<RoundTripReport, String> {
        let bytes = packet.to_rkyv_bytes()?;
        // `access` validates the bytes before any field is read.
        let archived = SidecarTelemetryPacket::access_archived(&bytes)?;
        Ok(RoundTripReport {
            archived_len: bytes.len(),
            packet: SidecarTelemetryPacket {
                schema_version: archived.schema_version.to_native(),
                timestamp_ms: archived.timestamp_ms.to_native(),
                workspace_slug: archived.workspace_slug.as_str().to_string(),
                drive_mode: archived.drive_mode.as_str().to_string(),
                primary_meter: archived.primary_meter.to_native(),
                state_hash: archived.state_hash.to_native(),
            },
        })
    }
}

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
    fn capability_round_trips_a_packet() {
        let pkt = SidecarTelemetryPacket {
            schema_version: 2,
            timestamp_ms: 9,
            workspace_slug: "w".into(),
            drive_mode: "Go".into(),
            primary_meter: 0.5,
            state_hash: 7,
        };
        let report = BinaryCodec.invoke(&pkt).unwrap();
        assert_eq!(report.packet, pkt);
        assert!(report.archived_len > 0);
    }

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
