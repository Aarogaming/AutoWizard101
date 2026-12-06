#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `mpck`: **Maelstrom Pack Cartridge (`.mpck`)** — versioned, SHA-256-sealed 6-block game
//! competence container and 7-stage typestate admission pipeline (`PROP-MPCK-CARTRIDGE-01`).
//!
//! # Core Invariant: Competence Travels, Authority Never Does
//! Unlike neural-weight containers with embedded `execute_tick()` loops, an `.mpck` file is
//! strictly **authoritative description + cryptographic provenance + replay evidence**:
//! 1. **No `execute_tick()`** exists on any [`MpckReader`] stage. Even [`MpckReader<Active>`]
//!    exposes only typed read-only getters and bounded capability requests; `GameInputLease` and
//!    `OperationScheduler` remain the sole runtime actuators.
//! 2. **No Raw OS Input in `frozen`:** [`MpckFrozenBlock`] rejects raw virtual keys, scan codes,
//!    and desktop pixel coordinates (`vk_`, `scancode`, `sendinput`, `click(`, `moveto(`).
//! 3. **Denial Floor & Capability Intersection:** [`FLOOR_DENIED_ACTIONS`] always wins, and
//!    `requested_capabilities ⊆ granted_capabilities ∩ PermissionPolicy::Allow` is enforced before
//!    reaching [`CapabilityVerified`].
//! 4. **Replay Provenance (`ObservedVerified` Only):** Synthetic self-test flags or `Predicted`
//!    outcomes never satisfy [`ReplayVerified`]; only [`OutcomeLabel::ObservedVerified`] records
//!    backed by complete [`EvidenceChain`] links count toward `MpckScorecardRef` gates.
//! 5. **Explicit Human Admission:** Reaching [`Admitted`] requires a signed/digest-bound
//!    [`MpckAdmissionRecord`] in the `audit` block plus [`ReviewDisposition::Approved`] on every
//!    overlay hunk.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.pack.cartridge",
        inputs: &["mpck-bytes"],
        outputs: &["admission-verdict"],
        subscribes: &[crate::data_service::DataTopic::Knowledge, crate::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::marker::PhantomData;
use serde::{Deserialize, Serialize};

use crate::card_stack::CardReversibility;
use crate::decision_record::{DecisionRecord, EvidenceChain, OutcomeLabel};
use crate::permission_floor::{
    PermissionActor, PermissionPolicy, PermissionVerdict, FLOOR_DENIED_ACTIONS,
};
use crate::routine_graph::RoutineGraph;
use crate::virtual_patch::{sha256_bytes, sha256_hex, ReviewDisposition};

/// 4-byte ASCII magic (`"MPCK"`) at offset `0x00`.
pub const MPCK_MAGIC: [u8; 4] = *b"MPCK";

/// Canonical `MPCK` binary container version (`1`).
pub const MPCK_FORMAT_VERSION: u16 = 1;

/// Fixed little-endian binary header byte length (`256` bytes).
pub const MPCK_HEADER_SIZE: u16 = 256;

/// Required block count (`6`: `identity`, `frozen`, `overlay`, `routines`, `evidence`, `audit`) in v1.
pub const MPCK_V1_BLOCK_COUNT: u32 = 6;

/// Maximum permitted manifest JSON byte length (`4 MiB`) to prevent allocation DoS on untrusted files.
pub const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// Authority flag bit (`1 << 0`) that is **unconditionally forbidden** in on-disk `.mpck` headers
/// (packs may never self-grant `Play` / `GameInputLease` actuation authority).
pub const FORBIDDEN_SELF_ACTUATE_AUTHORITY_BIT: u32 = 1 << 0;

/// Lifecycle qualification level declared by an `.mpck` manifest/header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum MpckQualificationState {
    /// Newly generated or converted draft pack; unverified.
    Candidate = 0,
    /// Schema- and integrity-verified against pinned build metadata.
    Verified = 1,
    /// Verified against replay scorecard coverage and accuracy gates.
    ReplayVerified = 2,
    /// Explicitly admitted by human/coordinator review in the `audit` block.
    Admitted = 3,
    /// Selected for host attachment (still cannot self-enable `Play` without `GameInputLease`).
    Active = 4,
}

impl MpckQualificationState {
    /// Decodes a `u32` header discriminant into [`MpckQualificationState`].
    #[must_use]
    pub const fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Candidate),
            1 => Some(Self::Verified),
            2 => Some(Self::ReplayVerified),
            3 => Some(Self::Admitted),
            4 => Some(Self::Active),
            _ => None,
        }
    }
}

/// Requested runtime interaction tier declared by an `.mpck` manifest/header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum MpckRuntimeTier {
    /// Zero-input observation, sensor evaluation, and Shadow Mode only.
    Observe = 0,
    /// Read-only HUD/overlay proposals without autonomous input actuation.
    Assist = 1,
    /// Bounded actuation under host-owned `GameInputLease` (never self-activated by the pack).
    Play = 2,
}

impl MpckRuntimeTier {
    /// Decodes a `u32` header discriminant into [`MpckRuntimeTier`].
    #[must_use]
    pub const fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Observe),
            1 => Some(Self::Assist),
            2 => Some(Self::Play),
            _ => None,
        }
    }
}

/// Canonical 6-block identifiers inside an `.mpck` v1 cartridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MpckBlockId {
    /// Block 1: `AdapterManifest` identity, fingerprint, archetype, skills, keep-outs, reversibility.
    Identity,
    /// Block 2: Immutable evaluator IDs, rule weights, schema version, and template hashes.
    Frozen,
    /// Block 3: `CandidatePatchSet` digest, local calibration overrides, adaptation weights & reviews.
    Overlay,
    /// Block 4: `RoutineGraph`s, `SubDeck`s, fact definitions, affordance rules & postconditions.
    Routines,
    /// Block 5: `DecisionRecord` samples, `EvidenceChain`s & replay scorecard metrics.
    Evidence,
    /// Block 6: `AuditChainRecord` tip digest, source trace digests & human admission record.
    Audit,
}

impl MpckBlockId {
    /// Canonical v1 block ordering (`identity`..`audit`).
    pub const ALL_V1: [Self; 6] = [
        Self::Identity,
        Self::Frozen,
        Self::Overlay,
        Self::Routines,
        Self::Evidence,
        Self::Audit,
    ];

    /// Canonical lowercase identifier string used in domain-separated block hashing.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Frozen => "frozen",
            Self::Overlay => "overlay",
            Self::Routines => "routines",
            Self::Evidence => "evidence",
            Self::Audit => "audit",
        }
    }
}

/// Fixed 256-byte little-endian binary header of an `.mpck` v1 file.
///
/// Layout (`0x00..0x100`):
/// - `0x00..0x04`: Magic `MPCK`
/// - `0x04..0x06`: `format_version` (`1`)
/// - `0x06..0x08`: `header_size` (`256`)
/// - `0x08..0x0C`: `capability_flags`
/// - `0x0C..0x10`: `authority_flags` (bit `0` forbidden self-actuation check)
/// - `0x10..0x14`: `qualification_state`
/// - `0x14..0x18`: `runtime_tier`
/// - `0x18..0x20`: `total_file_len`
/// - `0x20..0x30`: `pack_id` (16-byte UTF-8, NUL-padded)
/// - `0x30..0x40`: `game_id` (16-byte UTF-8, NUL-padded)
/// - `0x40..0x60`: `build_fingerprint_sha256` (32 bytes)
/// - `0x60..0x80`: `manifest_sha256` (32 bytes)
/// - `0x80..0x84`: `block_count` (`6`)
/// - `0x84..0x88`: `reserved_u32` (`0`)
/// - `0x88..0xA0`: `reserved_flags` (`[0u8; 24]`)
/// - `0xA0..0xB8`: bootstrap framing `(manifest_offset: u64, manifest_len: u64, blocks_data_offset: u64)`
/// - `0xB8..0xD8`: `header_sha256` (full 32-byte SHA-256 of `0x00..0x100` with `0xB8..0x100` zeroed)
/// - `0xD8..0x100`: `reserved_tail` (`[0u8; 40]`, must be zero)
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MpckHeader {
    /// Magic bytes (`b"MPCK"`).
    pub magic: [u8; 4],
    /// Container format version (`1`).
    pub format_version: u16,
    /// Header byte size (`256`).
    pub header_size: u16,
    /// Bitmask of coarse pack capability categories.
    pub capability_flags: u32,
    /// Bitmask of authority flags (`0` required for untrusted/portable cartridges).
    pub authority_flags: u32,
    /// [`MpckQualificationState`] discriminant.
    pub qualification_state: u32,
    /// [`MpckRuntimeTier`] discriminant.
    pub runtime_tier: u32,
    /// Exact total `.mpck` file length in bytes.
    pub total_file_len: u64,
    /// Fixed 16-byte UTF-8 NUL-padded `pack_id` prefix.
    pub pack_id: [u8; 16],
    /// Fixed 16-byte UTF-8 NUL-padded `game_id` prefix.
    pub game_id: [u8; 16],
    /// Raw 32-byte SHA-256 of the pinned build fingerprint string.
    pub build_fingerprint_sha256: [u8; 32],
    /// Raw 32-byte SHA-256 of the canonical JSON manifest slice.
    pub manifest_sha256: [u8; 32],
    /// Number of payload blocks (`6` in v1).
    pub block_count: u32,
    /// Must be `0` in v1.
    pub reserved_u32: u32,
    /// Must be all `0` in v1 (`24` bytes).
    pub reserved_flags: [u8; 24],
    /// Byte offset of the JSON manifest (`256` in v1).
    pub manifest_offset: u64,
    /// Byte length of the JSON manifest.
    pub manifest_len: u64,
    /// Byte offset where the 6 binary/JSON block payloads start (`>= manifest_offset + manifest_len`).
    pub blocks_data_offset: u64,
    /// Full 32-byte SHA-256 over the canonical 256-byte header (`0xB8..0x100` zeroed).
    pub header_sha256: [u8; 32],
    /// Trailing reserved bytes (`40` bytes, must be all `0`).
    pub reserved_tail: [u8; 40],
}

/// Fail-closed validation, capability, replay, and admission errors for `.mpck` operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MpckError {
    /// File buffer is shorter than [`MPCK_HEADER_SIZE`] (`256` bytes) or truncated.
    TruncatedBuffer {
        /// Actual byte length.
        actual: usize,
        /// Minimum required byte length.
        expected_at_least: usize,
    },
    /// Magic bytes at `0x00..0x04` were not `b"MPCK"`.
    BadMagic([u8; 4]),
    /// Unsupported format version (expected `1`).
    UnsupportedVersion(u16),
    /// Invalid header size field (expected `256`).
    InvalidHeaderSize(u16),
    /// Non-zero bytes found in reserved header slots or trailing NUL padding.
    NonZeroReservedBytes(&'static str),
    /// Header attempted to self-grant actuation authority (`authority_flags` bit `0`).
    SelfGrantedAuthorityRejected(u32),
    /// Invalid `qualification_state` or `runtime_tier` discriminant in header.
    InvalidHeaderEnum(&'static str, u32),
    /// Fixed 16-byte `pack_id` or `game_id` field was not valid UTF-8.
    InvalidFixedUtf8(&'static str),
    /// Header `total_file_len` did not match actual byte slice length.
    FileLengthMismatch {
        /// `total_file_len` field in header.
        declared: u64,
        /// Actual slice length.
        actual: u64,
    },
    /// Canonical 256-byte header SHA-256 mismatch.
    HeaderDigestMismatch,
    /// Manifest offset/length bounds are invalid or exceed [`MAX_MANIFEST_BYTES`].
    InvalidManifestGeometry {
        /// Declared manifest offset.
        offset: u64,
        /// Declared manifest length.
        length: u64,
    },
    /// Manifest SHA-256 in header did not match manifest JSON bytes.
    ManifestDigestMismatch,
    /// JSON schema deserialization failed (`deny_unknown_fields` enforced).
    SchemaParseFailed {
        /// Component (`"manifest"` or block ID).
        section: String,
        /// Parser error message.
        reason: String,
    },
    /// Header and JSON manifest disagreed on `pack_id`, `game_id`, `block_count`, or `qualification_state`.
    HeaderManifestMismatch(String),
    /// Block table did not contain the exact 6 canonical v1 blocks in non-overlapping bounds.
    InvalidBlockGeometry(String),
    /// Domain-separated SHA-256 digest of a block payload did not match its manifest entry.
    BlockDigestMismatch {
        /// Failing block ID.
        block: MpckBlockId,
        /// Expected 64-char hex SHA-256.
        expected: String,
        /// Computed 64-char hex SHA-256.
        actual: String,
    },
    /// `frozen` block contained a prohibited raw OS keycode or desktop coordinate token.
    RawInputTokenInFrozenBlock(String),
    /// Pack claimed `>= Verified` with an unpinned `"auto"` or empty `build_fingerprint`.
    UnpinnedBuildFingerprintForVerifiedState,
    /// Overlay block carries unapproved hunks/weights while claiming `>= Verified` or `Admitted`.
    UnapprovedOverlayHunks(String),
    /// Requested capability hits [`FLOOR_DENIED_ACTIONS`].
    FloorDeniedCapability(String),
    /// Requested capability was not present in `granted_capabilities`.
    UngrantedCapabilityRequested(String),
    /// Requested capability was denied or gated (`Ask`/`Deny`) by runtime [`PermissionPolicy`].
    PermissionPolicyRejected {
        /// Rejected capability string.
        capability: String,
        /// Verdict returned by [`PermissionPolicy`].
        verdict: PermissionVerdict,
    },
    /// Evidence block failed `scorecard_ref` coverage, accuracy, or `ObservedVerified` provenance gates.
    ReplayVerificationFailed(String),
    /// `audit` block lacked a valid human/coordinator [`MpckAdmissionRecord`] or review digest mismatched.
    AdmissionVerificationFailed(String),
    /// Serialization error while compiling an `.mpck` container.
    SerializationFailed(String),
}

fn encode_fixed_16(label: &'static str, s: &str) -> Result<[u8; 16], MpckError> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(MpckError::InvalidFixedUtf8(label));
    }
    let bytes = trimmed.as_bytes();
    // Truncate cleanly on a UTF-8 char boundary up to 16 bytes for the fixed header slot;
    // the full string lives in `MpckManifest` and is bound via `manifest_sha256`.
    let mut end = bytes.len().min(16);
    while end > 0 && core::str::from_utf8(&bytes[..end]).is_err() {
        end -= 1;
    }
    if end == 0 {
        return Err(MpckError::InvalidFixedUtf8(label));
    }
    let mut out = [0u8; 16];
    out[..end].copy_from_slice(&bytes[..end]);
    Ok(out)
}

fn decode_fixed_16<'a>(label: &'static str, raw: &'a [u8; 16]) -> Result<&'a str, MpckError> {
    let nul_pos = raw.iter().position(|&b| b == 0).unwrap_or(16);
    if nul_pos == 0 {
        return Err(MpckError::InvalidFixedUtf8(label));
    }
    if raw[nul_pos..].iter().any(|&b| b != 0) {
        return Err(MpckError::NonZeroReservedBytes(label));
    }
    core::str::from_utf8(&raw[..nul_pos]).map_err(|_| MpckError::InvalidFixedUtf8(label))
}

impl MpckHeader {
    /// Serializes this [`MpckHeader`] into a canonical `256`-byte little-endian buffer.
    #[must_use]
    pub fn to_le_bytes(&self) -> [u8; 256] {
        let mut buf = [0u8; 256];
        buf[0x00..0x04].copy_from_slice(&self.magic);
        buf[0x04..0x06].copy_from_slice(&self.format_version.to_le_bytes());
        buf[0x06..0x08].copy_from_slice(&self.header_size.to_le_bytes());
        buf[0x08..0x0C].copy_from_slice(&self.capability_flags.to_le_bytes());
        buf[0x0C..0x10].copy_from_slice(&self.authority_flags.to_le_bytes());
        buf[0x10..0x14].copy_from_slice(&self.qualification_state.to_le_bytes());
        buf[0x14..0x18].copy_from_slice(&self.runtime_tier.to_le_bytes());
        buf[0x18..0x20].copy_from_slice(&self.total_file_len.to_le_bytes());
        buf[0x20..0x30].copy_from_slice(&self.pack_id);
        buf[0x30..0x40].copy_from_slice(&self.game_id);
        buf[0x40..0x60].copy_from_slice(&self.build_fingerprint_sha256);
        buf[0x60..0x80].copy_from_slice(&self.manifest_sha256);
        buf[0x80..0x84].copy_from_slice(&self.block_count.to_le_bytes());
        buf[0x84..0x88].copy_from_slice(&self.reserved_u32.to_le_bytes());
        buf[0x88..0xA0].copy_from_slice(&self.reserved_flags);
        buf[0xA0..0xA8].copy_from_slice(&self.manifest_offset.to_le_bytes());
        buf[0xA8..0xB0].copy_from_slice(&self.manifest_len.to_le_bytes());
        buf[0xB0..0xB8].copy_from_slice(&self.blocks_data_offset.to_le_bytes());
        buf[0xB8..0xD8].copy_from_slice(&self.header_sha256);
        buf[0xD8..0x100].copy_from_slice(&self.reserved_tail);
        buf
    }

    /// Computes the canonical 32-byte SHA-256 of this header with `0xB8..0x100` zeroed.
    #[must_use]
    pub fn compute_canonical_sha256(&self) -> [u8; 32] {
        let mut copy = *self;
        copy.header_sha256 = [0u8; 32];
        copy.reserved_tail = [0u8; 40];
        let bytes = copy.to_le_bytes();
        sha256_bytes(&bytes)
    }

    /// Parses and validates the structural invariants of a 256-byte little-endian header.
    pub fn from_le_bytes(buf: &[u8; 256]) -> Result<Self, MpckError> {
        let mut magic = [0u8; 4];
        magic.copy_from_slice(&buf[0x00..0x04]);
        if magic != MPCK_MAGIC {
            return Err(MpckError::BadMagic(magic));
        }
        let format_version = u16::from_le_bytes([buf[0x04], buf[0x05]]);
        if format_version != MPCK_FORMAT_VERSION {
            return Err(MpckError::UnsupportedVersion(format_version));
        }
        let header_size = u16::from_le_bytes([buf[0x06], buf[0x07]]);
        if header_size != MPCK_HEADER_SIZE {
            return Err(MpckError::InvalidHeaderSize(header_size));
        }
        let capability_flags = u32::from_le_bytes([buf[0x08], buf[0x09], buf[0x0A], buf[0x0B]]);
        let authority_flags = u32::from_le_bytes([buf[0x0C], buf[0x0D], buf[0x0E], buf[0x0F]]);
        if (authority_flags & FORBIDDEN_SELF_ACTUATE_AUTHORITY_BIT) != 0 {
            return Err(MpckError::SelfGrantedAuthorityRejected(authority_flags));
        }
        let qualification_state = u32::from_le_bytes([buf[0x10], buf[0x11], buf[0x12], buf[0x13]]);
        if MpckQualificationState::from_u32(qualification_state).is_none() {
            return Err(MpckError::InvalidHeaderEnum(
                "qualification_state",
                qualification_state,
            ));
        }
        let runtime_tier = u32::from_le_bytes([buf[0x14], buf[0x15], buf[0x16], buf[0x17]]);
        if MpckRuntimeTier::from_u32(runtime_tier).is_none() {
            return Err(MpckError::InvalidHeaderEnum("runtime_tier", runtime_tier));
        }
        let total_file_len = u64::from_le_bytes([
            buf[0x18], buf[0x19], buf[0x1A], buf[0x1B], buf[0x1C], buf[0x1D], buf[0x1E], buf[0x1F],
        ]);
        let mut pack_id = [0u8; 16];
        pack_id.copy_from_slice(&buf[0x20..0x30]);
        let _ = decode_fixed_16("pack_id", &pack_id)?;
        let mut game_id = [0u8; 16];
        game_id.copy_from_slice(&buf[0x30..0x40]);
        let _ = decode_fixed_16("game_id", &game_id)?;

        let mut build_fingerprint_sha256 = [0u8; 32];
        build_fingerprint_sha256.copy_from_slice(&buf[0x40..0x60]);
        let mut manifest_sha256 = [0u8; 32];
        manifest_sha256.copy_from_slice(&buf[0x60..0x80]);

        let block_count = u32::from_le_bytes([buf[0x80], buf[0x81], buf[0x82], buf[0x83]]);
        if block_count != MPCK_V1_BLOCK_COUNT {
            return Err(MpckError::InvalidBlockGeometry(format!(
                "expected {} blocks in v1, got {block_count}",
                MPCK_V1_BLOCK_COUNT
            )));
        }
        let reserved_u32 = u32::from_le_bytes([buf[0x84], buf[0x85], buf[0x86], buf[0x87]]);
        if reserved_u32 != 0 {
            return Err(MpckError::NonZeroReservedBytes("reserved_u32"));
        }
        let mut reserved_flags = [0u8; 24];
        reserved_flags.copy_from_slice(&buf[0x88..0xA0]);
        if reserved_flags.iter().any(|&b| b != 0) {
            return Err(MpckError::NonZeroReservedBytes("reserved_flags"));
        }
        let manifest_offset = u64::from_le_bytes([
            buf[0xA0], buf[0xA1], buf[0xA2], buf[0xA3], buf[0xA4], buf[0xA5], buf[0xA6], buf[0xA7],
        ]);
        let manifest_len = u64::from_le_bytes([
            buf[0xA8], buf[0xA9], buf[0xAA], buf[0xAB], buf[0xAC], buf[0xAD], buf[0xAE], buf[0xAF],
        ]);
        let blocks_data_offset = u64::from_le_bytes([
            buf[0xB0], buf[0xB1], buf[0xB2], buf[0xB3], buf[0xB4], buf[0xB5], buf[0xB6], buf[0xB7],
        ]);
        let mut header_sha256 = [0u8; 32];
        header_sha256.copy_from_slice(&buf[0xB8..0xD8]);
        let mut reserved_tail = [0u8; 40];
        reserved_tail.copy_from_slice(&buf[0xD8..0x100]);
        if reserved_tail.iter().any(|&b| b != 0) {
            return Err(MpckError::NonZeroReservedBytes("reserved_tail"));
        }

        let hdr = Self {
            magic,
            format_version,
            header_size,
            capability_flags,
            authority_flags,
            qualification_state,
            runtime_tier,
            total_file_len,
            pack_id,
            game_id,
            build_fingerprint_sha256,
            manifest_sha256,
            block_count,
            reserved_u32,
            reserved_flags,
            manifest_offset,
            manifest_len,
            blocks_data_offset,
            header_sha256,
            reserved_tail,
        };
        if hdr.compute_canonical_sha256() != hdr.header_sha256 {
            return Err(MpckError::HeaderDigestMismatch);
        }
        Ok(hdr)
    }
}

/// Computes the domain-separated FIPS 180-4 SHA-256 hex digest of one `.mpck` block payload.
#[must_use]
pub fn compute_block_sha256_hex(id: MpckBlockId, payload: &[u8]) -> String {
    let mut framed = Vec::with_capacity(16 + payload.len());
    framed.extend_from_slice(b"MPCK-BLOCK-V1:");
    framed.extend_from_slice(id.as_str().as_bytes());
    framed.push(b':');
    framed.extend_from_slice(payload);
    sha256_hex(&framed)
}

/// Byte range and SHA-256 descriptor for one block inside [`MpckManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckBlockEntry {
    /// Block identifier (`identity`..`audit`).
    pub id: MpckBlockId,
    /// Absolute byte offset in the `.mpck` file.
    pub offset: u64,
    /// Exact byte length of this block's canonical JSON payload.
    pub length: u64,
    /// Lowercase 64-char hex domain-separated SHA-256 (`compute_block_sha256_hex`).
    pub sha256: String,
}

/// Digest-pinned external blob reference (ONNX/WASM sidecars stay external in v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckExternalBlobRef {
    /// Symbolic blob ID (e.g., `"wasm.minecraft_inventory"`).
    pub blob_id: String,
    /// Relative workspace/sidecar path (`sidecars/mc_inv.wasm`).
    pub relative_path: String,
    /// Lowercase 64-char hex SHA-256 of the external artifact.
    pub sha256: String,
    /// SPDX license identifier (`"Apache-2.0"`, `"MIT"`) enforcing packaging lawfulness.
    pub license_spdx: String,
}

/// Minimum replay scorecard thresholds required to advance a pack to [`ReplayVerified`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckScorecardRef {
    /// SHA-256 digest of the scorecard report JSON.
    pub sha256: String,
    /// Minimum required fraction `[0.0, 1.0]` of decision samples carrying `ObservedVerified`.
    pub min_labeled_coverage: f64,
    /// Minimum required decision accuracy `[0.0, 1.0]` across `ObservedVerified` samples.
    pub min_accuracy: f64,
}

/// Canonical JSON manifest stored immediately after the 256-byte [`MpckHeader`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckManifest {
    /// Manifest schema version (`1`).
    pub schema_version: u32,
    /// Format tag (`"MPCK"`).
    pub format: String,
    /// Unique cartridge identifier (`"w101-quest-core"`).
    pub pack_id: String,
    /// Canonical game workspace slug (`"w101"`, `"minecraft"`).
    pub game_id: String,
    /// Pack revision SemVer/tag (`"w101-v1.4.0"`).
    pub pack_revision: String,
    /// Required Maelstrom engine SemVer compatibility (`"0.1.0"`).
    pub engine_compat: String,
    /// Pinned target executable SHA-256 or build tag (`"auto"` allowed only for `Candidate`).
    pub build_fingerprint: String,
    /// Control archetype (`"3d-action"`, `"turn-based-rpg"`, `"desktop-uia"`).
    pub archetype: String,
    /// Claimed qualification state.
    pub qualification_state: MpckQualificationState,
    /// Requested runtime interaction tier (`Observe`, `Assist`, `Play`).
    pub runtime_tier: MpckRuntimeTier,
    /// Capabilities requested by routines/sensors in this cartridge.
    pub requested_capabilities: Vec<String>,
    /// Capabilities granted to this cartridge at packaging/review time.
    pub granted_capabilities: Vec<String>,
    /// Mandatory keep-out semantic categories (`"crown_shop_purchase"`, `"volume_change"`).
    pub keep_out_semantics: Vec<String>,
    /// Default reversibility ceiling when a card omits one.
    pub default_reversibility: CardReversibility,
    /// Ordered 6-block descriptor table.
    pub blocks: Vec<MpckBlockEntry>,
    /// External digest-pinned sidecar blobs (never embedded weights).
    pub external_blobs: Vec<MpckExternalBlobRef>,
    /// Replay scorecard thresholds gating [`ReplayVerified`].
    pub scorecard_ref: MpckScorecardRef,
}

/// Block 1 (`identity`): Game contract identity & safety boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckIdentityBlock {
    /// Game workspace ID.
    pub game_id: String,
    /// Pack revision string.
    pub pack_revision: String,
    /// Archetype slug.
    pub archetype: String,
    /// Engine SemVer compatibility.
    pub engine_compat: String,
    /// Pinned target build fingerprint.
    pub build_fingerprint: String,
    /// Inherited Maelstrom core skill IDs (`"skill.locomotion.wasd3d"`, etc.).
    pub inherits_skills: Vec<String>,
    /// Keep-out semantic boundaries carried with the pack.
    pub keep_out_semantics: Vec<String>,
    /// Default reversibility tier.
    pub default_reversibility: CardReversibility,
}

/// Block 2 (`frozen`): Immutable decision core (strictly free of raw OS keycodes/coordinates).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckFrozenBlock {
    /// Deterministic evaluator identifiers (`"w101.combat_turn_v1"`, etc.).
    pub evaluator_ids: Vec<String>,
    /// Soft-coded ranking weights (`BTreeMap` ensures canonical JSON key order).
    pub rule_weights: BTreeMap<String, f64>,
    /// Adapter manifest schema version (`1`).
    pub manifest_schema_version: u32,
    /// Template asset SHA-256 digests (`template_id -> sha256`).
    pub template_hashes: BTreeMap<String, String>,
}

/// Per-hunk/weight reviewer disposition inside [`MpckOverlayBlock`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckOverlayReviewRecord {
    /// Target hunk or adaptation key ID.
    pub item_id: String,
    /// Human/coordinator reviewer identifier.
    pub reviewer: String,
    /// Explicit review decision (`Approved` required before promotion/admission).
    pub disposition: ReviewDisposition,
}

/// Block 3 (`overlay`): Calibrated machine/session adaptations & `CandidatePatchSet` bindings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckOverlayBlock {
    /// Optional SHA-256 digest of a [`crate::virtual_patch::CandidatePatchSet`].
    pub candidate_patch_set_digest: Option<String>,
    /// Machine/session calibration overrides (`key -> canonical JSON/scalar string`).
    pub calibration_overrides: BTreeMap<String, String>,
    /// Bounded adaptation delta weights (`key -> delta`).
    pub adaptation_weights: BTreeMap<String, f64>,
    /// Explicit reviewer decisions covering overlay hunks and adaptation deltas.
    pub reviewer_decisions: Vec<MpckOverlayReviewRecord>,
}

/// Block 4 (`routines`): Reusable [`RoutineGraph`]s, `SubDeck`s, facts & postconditions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckRoutinesBlock {
    /// Versioned routine graphs.
    pub routine_graphs: Vec<RoutineGraph>,
    /// Symbolic `SubDeck` identifiers.
    pub subdecks: Vec<String>,
    /// Published canonical fact keys (`"vital.health_ratio"`, etc.).
    pub fact_definitions: Vec<String>,
    /// Symbolic affordance precondition rule IDs.
    pub affordance_rules: Vec<String>,
    /// Required postcondition descriptions/masks keyed by card or routine ID.
    pub postconditions: BTreeMap<String, String>,
    /// Versioned declarative `BuildSpec` definitions (`PROP-UNIVERSAL-GOAL-01`).
    #[serde(default)]
    pub build_specs: Vec<crate::universal_goal::BuildSpec>,
    /// SHA-256 digests pinning companion domain JSON tables (`filename -> sha256`).
    #[serde(default)]
    pub data_table_digests: BTreeMap<String, String>,
}

/// Aggregated replay scorecard metrics stored inside [`MpckEvidenceBlock`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckScorecardSummary {
    /// Total decision records evaluated.
    pub total_samples: usize,
    /// Count of samples carrying [`OutcomeLabel::ObservedVerified`].
    pub observed_verified_samples: usize,
    /// Empirical recommendation/outcome agreement across `ObservedVerified` samples `[0.0, 1.0]`.
    pub verified_accuracy: f64,
    /// Ablation tags exercised during offline replay scoring.
    pub ablation_tags: Vec<String>,
}

/// Block 5 (`evidence`): Replay [`DecisionRecord`]s, [`EvidenceChain`]s & scorecard summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckEvidenceBlock {
    /// Sampled or complete replay [`DecisionRecord`]s.
    pub decision_samples: Vec<DecisionRecord>,
    /// Causal 5W1H+BDA [`EvidenceChain`] links (`observation -> fact -> proposal -> receipt -> outcome`).
    pub evidence_chains: Vec<EvidenceChain>,
    /// Computed scorecard metrics checked against [`MpckScorecardRef`].
    pub scorecard: MpckScorecardSummary,
}

/// Explicit human/coordinator admission stamp inside [`MpckAuditBlock`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckAdmissionRecord {
    /// Human/coordinator identity that admitted the cartridge.
    pub reviewer_id: String,
    /// SHA-256 digest of the reviewed manifest/scorecard bundle.
    pub review_digest_sha256: String,
    /// ISO-8601 UTC timestamp string recorded by caller.
    pub admitted_at_utc: String,
    /// Bounded scope / audit notes.
    pub notes: String,
}

/// Block 6 (`audit`): Hash-chained `.tip` anchor, source trace provenance & admission record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MpckAuditBlock {
    /// Terminal SHA-256 `.tip` of the workspace `AuditChainRecord` log.
    pub audit_tip_sha256: String,
    /// Number of hash-chained audit events backing `audit_tip_sha256`.
    pub audit_record_count: u64,
    /// SHA-256 digests of raw demonstration/replay source traces.
    pub source_trace_digests: Vec<String>,
    /// Tool/compiler identity (`"maelstrom-mpck-compiler/v1"`, `"maelstrom-si-v3-bridge/v1"`).
    pub generator_identity: String,
    /// ISO-8601 UTC creation timestamp supplied by caller.
    pub created_at_utc: String,
    /// Optional human admission stamp (mandatory to advance to [`Admitted`]).
    pub admission_record: Option<MpckAdmissionRecord>,
}

/// Complete 6-block input bundle consumed by [`MpckWriter::pack`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MpckPackInput {
    /// Unique cartridge ID.
    pub pack_id: String,
    /// Coarse header capability bitmask (`0` default).
    pub capability_flags: u32,
    /// Claimed qualification state (`Candidate` by default).
    pub qualification_state: MpckQualificationState,
    /// Requested runtime tier (`Observe` by default).
    pub runtime_tier: MpckRuntimeTier,
    /// Requested symbolic capabilities.
    pub requested_capabilities: Vec<String>,
    /// Granted symbolic capabilities.
    pub granted_capabilities: Vec<String>,
    /// External sidecar blob references.
    pub external_blobs: Vec<MpckExternalBlobRef>,
    /// Replay scorecard gate thresholds.
    pub scorecard_ref: MpckScorecardRef,
    /// Block 1: Identity.
    pub identity: MpckIdentityBlock,
    /// Block 2: Frozen core.
    pub frozen: MpckFrozenBlock,
    /// Block 3: Adaptation overlay.
    pub overlay: MpckOverlayBlock,
    /// Block 4: Routines & subdecks.
    pub routines: MpckRoutinesBlock,
    /// Block 5: Replay evidence.
    pub evidence: MpckEvidenceBlock,
    /// Block 6: Audit provenance & admission.
    pub audit: MpckAuditBlock,
}

/// Deterministic `.mpck` v1 binary container writer.
pub struct MpckWriter;

impl MpckWriter {
    /// Compiles `input` into a sealed `.mpck` v1 byte vector with canonical JSON block digests
    /// and a 256-byte SHA-256-authenticated [`MpckHeader`].
    pub fn pack(input: &MpckPackInput) -> Result<Vec<u8>, MpckError> {
        let pack_id_16 = encode_fixed_16("pack_id", &input.pack_id)?;
        let game_id_16 = encode_fixed_16("game_id", &input.identity.game_id)?;

        let b_identity = serde_json::to_vec(&input.identity)
            .map_err(|e| MpckError::SerializationFailed(format!("identity: {e}")))?;
        let b_frozen = serde_json::to_vec(&input.frozen)
            .map_err(|e| MpckError::SerializationFailed(format!("frozen: {e}")))?;
        let b_overlay = serde_json::to_vec(&input.overlay)
            .map_err(|e| MpckError::SerializationFailed(format!("overlay: {e}")))?;
        let b_routines = serde_json::to_vec(&input.routines)
            .map_err(|e| MpckError::SerializationFailed(format!("routines: {e}")))?;
        let b_evidence = serde_json::to_vec(&input.evidence)
            .map_err(|e| MpckError::SerializationFailed(format!("evidence: {e}")))?;
        let b_audit = serde_json::to_vec(&input.audit)
            .map_err(|e| MpckError::SerializationFailed(format!("audit: {e}")))?;

        let payloads: [(MpckBlockId, &[u8]); 6] = [
            (MpckBlockId::Identity, &b_identity),
            (MpckBlockId::Frozen, &b_frozen),
            (MpckBlockId::Overlay, &b_overlay),
            (MpckBlockId::Routines, &b_routines),
            (MpckBlockId::Evidence, &b_evidence),
            (MpckBlockId::Audit, &b_audit),
        ];

        // Two-pass offset computation: pass 1 uses placeholder offsets to measure exact manifest JSON
        // byte length; pass 2 writes exact fixed-width/final offsets (re-measuring if digit width grew).
        let build_manifest = |blocks_start: u64| -> Result<(MpckManifest, Vec<u8>), MpckError> {
            let mut cursor = blocks_start;
            let mut entries = Vec::with_capacity(6);
            for (id, bytes) in payloads {
                let len = bytes.len() as u64;
                entries.push(MpckBlockEntry {
                    id,
                    offset: cursor,
                    length: len,
                    sha256: compute_block_sha256_hex(id, bytes),
                });
                cursor = cursor.saturating_add(len);
            }
            let manifest = MpckManifest {
                schema_version: 1,
                format: String::from("MPCK"),
                pack_id: input.pack_id.clone(),
                game_id: input.identity.game_id.clone(),
                pack_revision: input.identity.pack_revision.clone(),
                engine_compat: input.identity.engine_compat.clone(),
                build_fingerprint: input.identity.build_fingerprint.clone(),
                archetype: input.identity.archetype.clone(),
                qualification_state: input.qualification_state,
                runtime_tier: input.runtime_tier,
                requested_capabilities: input.requested_capabilities.clone(),
                granted_capabilities: input.granted_capabilities.clone(),
                keep_out_semantics: input.identity.keep_out_semantics.clone(),
                default_reversibility: input.identity.default_reversibility,
                blocks: entries,
                external_blobs: input.external_blobs.clone(),
                scorecard_ref: input.scorecard_ref.clone(),
            };
            let bytes = serde_json::to_vec(&manifest)
                .map_err(|e| MpckError::SerializationFailed(format!("manifest: {e}")))?;
            Ok((manifest, bytes))
        };

        let manifest_offset = u64::from(MPCK_HEADER_SIZE);
        let (_, probe_bytes) = build_manifest(manifest_offset + 4096)?;
        // Add generous 64-byte zero padding after manifest so offset digit changes never collide.
        let blocks_data_offset = ((manifest_offset + probe_bytes.len() as u64 + 64) + 7) & !7;
        let (_manifest, manifest_bytes) = build_manifest(blocks_data_offset)?;
        let manifest_len = manifest_bytes.len() as u64;
        if manifest_offset + manifest_len > blocks_data_offset {
            return Err(MpckError::SerializationFailed(String::from(
                "manifest length exceeded reserved bootstrap pad",
            )));
        }

        let total_payload_len: u64 = payloads.iter().map(|(_, b)| b.len() as u64).sum();
        let total_file_len = blocks_data_offset.saturating_add(total_payload_len);

        let mut hdr = MpckHeader {
            magic: MPCK_MAGIC,
            format_version: MPCK_FORMAT_VERSION,
            header_size: MPCK_HEADER_SIZE,
            capability_flags: input.capability_flags,
            authority_flags: 0,
            qualification_state: input.qualification_state as u32,
            runtime_tier: input.runtime_tier as u32,
            total_file_len,
            pack_id: pack_id_16,
            game_id: game_id_16,
            build_fingerprint_sha256: sha256_bytes(input.identity.build_fingerprint.as_bytes()),
            manifest_sha256: sha256_bytes(&manifest_bytes),
            block_count: MPCK_V1_BLOCK_COUNT,
            reserved_u32: 0,
            reserved_flags: [0u8; 24],
            manifest_offset,
            manifest_len,
            blocks_data_offset,
            header_sha256: [0u8; 32],
            reserved_tail: [0u8; 40],
        };
        hdr.header_sha256 = hdr.compute_canonical_sha256();

        let mut out = Vec::with_capacity(total_file_len as usize);
        out.extend_from_slice(&hdr.to_le_bytes());
        out.extend_from_slice(&manifest_bytes);
        let pad_len = (blocks_data_offset - (manifest_offset + manifest_len)) as usize;
        out.resize(out.len() + pad_len, 0u8);
        for (_, bytes) in payloads {
            out.extend_from_slice(bytes);
        }
        Ok(out)
    }
}

/// Typestate stage 0: unverified raw `.mpck` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raw;
/// Typestate stage 1: header SHA-256, manifest SHA-256, and all 6 block digests verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntegrityVerified;
/// Typestate stage 2: all 6 blocks parsed with `deny_unknown_fields` and no raw OS tokens in `frozen`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaVerified;
/// Typestate stage 3: `FLOOR_DENIED_ACTIONS` and `requested ⊆ granted ∩ PermissionPolicy` verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilityVerified;
/// Typestate stage 4: `ObservedVerified` replay coverage, accuracy, and `EvidenceChain`s verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayVerified;
/// Typestate stage 5: human/coordinator `MpckAdmissionRecord` and `Approved` overlay hunks verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Admitted;
/// Typestate stage 6: read-only host-selectable pack (exposes typed getters only; zero `execute_tick`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Active;

#[derive(Debug, Clone)]
struct ParsedMpckBlocks {
    identity: MpckIdentityBlock,
    frozen: MpckFrozenBlock,
    overlay: MpckOverlayBlock,
    routines: MpckRoutinesBlock,
    evidence: MpckEvidenceBlock,
    audit: MpckAuditBlock,
}

/// 7-stage typestate `.mpck` reader enforcing `Raw -> IntegrityVerified -> SchemaVerified ->
/// CapabilityVerified -> ReplayVerified -> Admitted -> Active`.
#[derive(Debug, Clone)]
pub struct MpckReader<Stage> {
    bytes: Vec<u8>,
    header: Option<MpckHeader>,
    manifest: Option<MpckManifest>,
    blocks: Option<ParsedMpckBlocks>,
    effective_capabilities: Vec<String>,
    _stage: PhantomData<Stage>,
}

fn contains_prohibited_frozen_token(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("vk_")
        || lower.contains("scancode")
        || lower.contains("sendinput")
        || lower.starts_with("click(")
        || lower.starts_with("moveto(")
        || lower.contains("keyeventf_")
}

impl MpckReader<Raw> {
    /// Wraps untrusted `.mpck` bytes in [`MpckReader<Raw>`].
    #[must_use]
    pub const fn from_bytes(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            header: None,
            manifest: None,
            blocks: None,
            effective_capabilities: Vec::new(),
            _stage: PhantomData,
        }
    }

    /// Stage 1: Verifies header layout, zeroed reserved bytes, `header_sha256`, `manifest_sha256`,
    /// zero-filled padding between manifest and blocks, non-overlapping 6-block geometry, and all
    /// 6 domain-separated block SHA-256 digests.
    pub fn verify_integrity(self) -> Result<MpckReader<IntegrityVerified>, MpckError> {
        if self.bytes.len() < usize::from(MPCK_HEADER_SIZE) {
            return Err(MpckError::TruncatedBuffer {
                actual: self.bytes.len(),
                expected_at_least: usize::from(MPCK_HEADER_SIZE),
            });
        }
        let mut hdr_bytes = [0u8; 256];
        hdr_bytes.copy_from_slice(&self.bytes[..256]);
        let header = MpckHeader::from_le_bytes(&hdr_bytes)?;

        if header.total_file_len != self.bytes.len() as u64 {
            return Err(MpckError::FileLengthMismatch {
                declared: header.total_file_len,
                actual: self.bytes.len() as u64,
            });
        }
        if header.manifest_offset != u64::from(MPCK_HEADER_SIZE)
            || header.manifest_len == 0
            || header.manifest_len > MAX_MANIFEST_BYTES
            || header.manifest_offset.saturating_add(header.manifest_len)
                > header.blocks_data_offset
            || header.blocks_data_offset > header.total_file_len
        {
            return Err(MpckError::InvalidManifestGeometry {
                offset: header.manifest_offset,
                length: header.manifest_len,
            });
        }

        let m_start = header.manifest_offset as usize;
        let m_end = (header.manifest_offset + header.manifest_len) as usize;
        let b_start = header.blocks_data_offset as usize;
        if self.bytes[m_end..b_start].iter().any(|&b| b != 0) {
            return Err(MpckError::NonZeroReservedBytes("manifest_alignment_pad"));
        }

        let manifest_slice = &self.bytes[m_start..m_end];
        if sha256_bytes(manifest_slice) != header.manifest_sha256 {
            return Err(MpckError::ManifestDigestMismatch);
        }
        let manifest: MpckManifest =
            serde_json::from_slice(manifest_slice).map_err(|e| MpckError::SchemaParseFailed {
                section: String::from("manifest"),
                reason: e.to_string(),
            })?;

        if manifest.schema_version != 1 || manifest.format != "MPCK" {
            return Err(MpckError::HeaderManifestMismatch(String::from(
                "manifest format/schema_version must be MPCK v1",
            )));
        }
        let hdr_pack_prefix = decode_fixed_16("pack_id", &header.pack_id)?;
        let hdr_game_prefix = decode_fixed_16("game_id", &header.game_id)?;
        if !manifest.pack_id.starts_with(hdr_pack_prefix)
            || !manifest.game_id.starts_with(hdr_game_prefix)
        {
            return Err(MpckError::HeaderManifestMismatch(String::from(
                "pack_id or game_id prefix mismatch between header and manifest",
            )));
        }
        if sha256_bytes(manifest.build_fingerprint.as_bytes()) != header.build_fingerprint_sha256 {
            return Err(MpckError::HeaderManifestMismatch(String::from(
                "build_fingerprint_sha256 mismatch",
            )));
        }
        if manifest.qualification_state as u32 != header.qualification_state
            || manifest.runtime_tier as u32 != header.runtime_tier
        {
            return Err(MpckError::HeaderManifestMismatch(String::from(
                "qualification_state or runtime_tier mismatch",
            )));
        }
        if manifest.blocks.len() != MPCK_V1_BLOCK_COUNT as usize {
            return Err(MpckError::InvalidBlockGeometry(format!(
                "manifest contains {} blocks, expected 6",
                manifest.blocks.len()
            )));
        }

        let mut expected_cursor = header.blocks_data_offset;
        for (idx, expected_id) in MpckBlockId::ALL_V1.iter().enumerate() {
            let entry = &manifest.blocks[idx];
            if entry.id != *expected_id {
                return Err(MpckError::InvalidBlockGeometry(format!(
                    "block index {idx} must be {}, got {}",
                    expected_id.as_str(),
                    entry.id.as_str()
                )));
            }
            if entry.offset != expected_cursor {
                return Err(MpckError::InvalidBlockGeometry(format!(
                    "non-contiguous block {} at offset {} (expected {expected_cursor})",
                    entry.id.as_str(),
                    entry.offset
                )));
            }
            let end = entry
                .offset
                .checked_add(entry.length)
                .ok_or_else(|| MpckError::InvalidBlockGeometry(String::from("offset overflow")))?;
            if end > header.total_file_len {
                return Err(MpckError::InvalidBlockGeometry(format!(
                    "block {} exceeds total_file_len",
                    entry.id.as_str()
                )));
            }
            let slice = &self.bytes[entry.offset as usize..end as usize];
            let actual_hex = compute_block_sha256_hex(entry.id, slice);
            if actual_hex != entry.sha256 {
                return Err(MpckError::BlockDigestMismatch {
                    block: entry.id,
                    expected: entry.sha256.clone(),
                    actual: actual_hex,
                });
            }
            expected_cursor = end;
        }
        if expected_cursor != header.total_file_len {
            return Err(MpckError::InvalidBlockGeometry(String::from(
                "trailing unindexed bytes after audit block",
            )));
        }

        Ok(MpckReader {
            bytes: self.bytes,
            header: Some(header),
            manifest: Some(manifest),
            blocks: None,
            effective_capabilities: Vec::new(),
            _stage: PhantomData,
        })
    }
}

impl MpckReader<IntegrityVerified> {
    /// Borrows the verified 256-byte [`MpckHeader`].
    #[must_use]
    pub fn header(&self) -> Option<&MpckHeader> {
        self.header.as_ref()
    }

    /// Borrows the integrity-verified [`MpckManifest`].
    #[must_use]
    pub fn manifest(&self) -> Option<&MpckManifest> {
        self.manifest.as_ref()
    }

    /// Stage 2: Parses all 6 blocks under `deny_unknown_fields`, checks cross-block identity
    /// agreement, bans raw OS input tokens in `frozen`, and enforces pinned build fingerprints &
    /// overlay approval invariants for non-`Candidate` states.
    pub fn verify_schema(self) -> Result<MpckReader<SchemaVerified>, MpckError> {
        let Some(manifest) = self.manifest.as_ref() else {
            return Err(MpckError::HeaderManifestMismatch(String::from(
                "missing manifest",
            )));
        };
        let slice_for = |idx: usize| -> &[u8] {
            let e = &manifest.blocks[idx];
            &self.bytes[e.offset as usize..(e.offset + e.length) as usize]
        };

        let identity: MpckIdentityBlock =
            serde_json::from_slice(slice_for(0)).map_err(|e| MpckError::SchemaParseFailed {
                section: String::from("identity"),
                reason: e.to_string(),
            })?;
        let frozen: MpckFrozenBlock =
            serde_json::from_slice(slice_for(1)).map_err(|e| MpckError::SchemaParseFailed {
                section: String::from("frozen"),
                reason: e.to_string(),
            })?;
        let overlay: MpckOverlayBlock =
            serde_json::from_slice(slice_for(2)).map_err(|e| MpckError::SchemaParseFailed {
                section: String::from("overlay"),
                reason: e.to_string(),
            })?;
        let routines: MpckRoutinesBlock =
            serde_json::from_slice(slice_for(3)).map_err(|e| MpckError::SchemaParseFailed {
                section: String::from("routines"),
                reason: e.to_string(),
            })?;
        let evidence: MpckEvidenceBlock =
            serde_json::from_slice(slice_for(4)).map_err(|e| MpckError::SchemaParseFailed {
                section: String::from("evidence"),
                reason: e.to_string(),
            })?;
        let audit: MpckAuditBlock =
            serde_json::from_slice(slice_for(5)).map_err(|e| MpckError::SchemaParseFailed {
                section: String::from("audit"),
                reason: e.to_string(),
            })?;

        if identity.game_id != manifest.game_id
            || identity.pack_revision != manifest.pack_revision
            || identity.build_fingerprint != manifest.build_fingerprint
        {
            return Err(MpckError::HeaderManifestMismatch(String::from(
                "identity block disagrees with manifest metadata",
            )));
        }

        // Safety Rule 2: No raw OS input tokens in frozen block.
        for eval_id in &frozen.evaluator_ids {
            if contains_prohibited_frozen_token(eval_id) {
                return Err(MpckError::RawInputTokenInFrozenBlock(eval_id.clone()));
            }
        }
        for key in frozen.rule_weights.keys() {
            if contains_prohibited_frozen_token(key) {
                return Err(MpckError::RawInputTokenInFrozenBlock(key.clone()));
            }
        }

        // Validate every embedded declarative BuildSpec fail-closed (`PROP-UNIVERSAL-GOAL-01`).
        // When the manifest declares bound functions (`affordance_rules`) or sensors
        // (`fact_definitions`), every step's `adapter_capability_id` must bind to one of them.
        let mut bound_caps: Vec<String> =
            Vec::with_capacity(routines.affordance_rules.len() + routines.fact_definitions.len());
        bound_caps.extend(routines.affordance_rules.iter().cloned());
        bound_caps.extend(routines.fact_definitions.iter().cloned());
        for spec in &routines.build_specs {
            let report = spec.validate(&bound_caps);
            if !report.ok {
                return Err(MpckError::SchemaParseFailed {
                    section: String::from("routines.build_specs"),
                    reason: format!(
                        "build_spec '{}' failed validation: {}",
                        spec.spec_id,
                        report.errors.join("; ")
                    ),
                });
            }
        }

        // Safety Rule 9: Non-Candidate states require a pinned build fingerprint (never "auto").
        if manifest.qualification_state >= MpckQualificationState::Verified {
            let fp = manifest.build_fingerprint.trim();
            if fp.is_empty() || fp.eq_ignore_ascii_case("auto") {
                return Err(MpckError::UnpinnedBuildFingerprintForVerifiedState);
            }
        }

        // Safety Rule 8: If overlay carries candidate patch digest or adaptation weights on a
        // Verified+ pack, every overlay item must have an explicit `ReviewDisposition::Approved`.
        let has_overlay_mutations =
            overlay.candidate_patch_set_digest.is_some() || !overlay.adaptation_weights.is_empty();
        if has_overlay_mutations && manifest.qualification_state >= MpckQualificationState::Verified
        {
            if overlay.reviewer_decisions.is_empty()
                || overlay.reviewer_decisions.iter().any(|r| {
                    r.disposition != ReviewDisposition::Approved || r.reviewer.trim().is_empty()
                })
            {
                return Err(MpckError::UnapprovedOverlayHunks(String::from(
                    "overlay mutations require ReviewDisposition::Approved with non-empty reviewer",
                )));
            }
        }

        Ok(MpckReader {
            bytes: self.bytes,
            header: self.header,
            manifest: self.manifest,
            blocks: Some(ParsedMpckBlocks {
                identity,
                frozen,
                overlay,
                routines,
                evidence,
                audit,
            }),
            effective_capabilities: Vec::new(),
            _stage: PhantomData,
        })
    }
}

impl MpckReader<SchemaVerified> {
    /// Borrows the schema-verified [`MpckManifest`].
    #[must_use]
    pub fn manifest(&self) -> Option<&MpckManifest> {
        self.manifest.as_ref()
    }

    /// Borrows the parsed [`MpckIdentityBlock`].
    #[must_use]
    pub fn identity_block(&self) -> Option<&MpckIdentityBlock> {
        self.blocks.as_ref().map(|b| &b.identity)
    }

    /// Borrows the parsed [`MpckAuditBlock`].
    #[must_use]
    pub fn audit_block(&self) -> Option<&MpckAuditBlock> {
        self.blocks.as_ref().map(|b| &b.audit)
    }

    /// Stage 3: Enforces [`FLOOR_DENIED_ACTIONS`] unconditionally, verifies
    /// `requested_capabilities ⊆ granted_capabilities`, and intersects every requested capability
    /// with `policy.evaluate(actor, cap) == PermissionVerdict::Allow`.
    pub fn verify_capabilities(
        mut self,
        actor: &PermissionActor,
        policy: &PermissionPolicy,
    ) -> Result<MpckReader<CapabilityVerified>, MpckError> {
        let Some(manifest) = self.manifest.as_ref() else {
            return Err(MpckError::HeaderManifestMismatch(String::from(
                "missing manifest",
            )));
        };

        let granted_set: BTreeSet<&str> = manifest
            .granted_capabilities
            .iter()
            .map(String::as_str)
            .collect();
        for &cap in &granted_set {
            if FLOOR_DENIED_ACTIONS.contains(&cap) {
                return Err(MpckError::FloorDeniedCapability(String::from(cap)));
            }
        }

        let mut effective = Vec::with_capacity(manifest.requested_capabilities.len());
        for req in &manifest.requested_capabilities {
            let cap = req.as_str();
            if FLOOR_DENIED_ACTIONS.contains(&cap) {
                return Err(MpckError::FloorDeniedCapability(req.clone()));
            }
            if !granted_set.contains(cap) {
                return Err(MpckError::UngrantedCapabilityRequested(req.clone()));
            }
            let verdict = policy.evaluate(actor, cap);
            if verdict != PermissionVerdict::Allow {
                return Err(MpckError::PermissionPolicyRejected {
                    capability: req.clone(),
                    verdict,
                });
            }
            effective.push(req.clone());
        }
        self.effective_capabilities = effective;

        Ok(MpckReader {
            bytes: self.bytes,
            header: self.header,
            manifest: self.manifest,
            blocks: self.blocks,
            effective_capabilities: self.effective_capabilities,
            _stage: PhantomData,
        })
    }
}

impl MpckReader<CapabilityVerified> {
    /// Stage 4: Verifies replay evidence strictly from [`OutcomeLabel::ObservedVerified`] records
    /// and complete [`EvidenceChain`] provenance against `manifest.scorecard_ref`.
    pub fn verify_replay(self) -> Result<MpckReader<ReplayVerified>, MpckError> {
        let (Some(manifest), Some(blocks)) = (self.manifest.as_ref(), self.blocks.as_ref()) else {
            return Err(MpckError::ReplayVerificationFailed(String::from(
                "missing manifest or blocks",
            )));
        };
        let ev = &blocks.evidence;
        if ev.decision_samples.is_empty() {
            return Err(MpckError::ReplayVerificationFailed(String::from(
                "evidence block contains 0 DecisionRecord samples",
            )));
        }
        if ev.evidence_chains.is_empty() || ev.evidence_chains.iter().any(|c| !c.is_complete()) {
            return Err(MpckError::ReplayVerificationFailed(String::from(
                "evidence block requires non-empty complete EvidenceChain provenance",
            )));
        }

        let total = ev.decision_samples.len();
        let mut observed_verified = 0usize;
        let mut verified_hits = 0usize;
        for rec in &ev.decision_samples {
            if let Some(out) = &rec.outcome {
                if out.label == OutcomeLabel::ObservedVerified {
                    observed_verified += 1;
                    let matched = rec
                        .recommended_action_id
                        .as_deref()
                        .is_some_and(|r| r == out.action_id.as_str())
                        && out.succeeded == Some(true);
                    if matched {
                        verified_hits += 1;
                    }
                }
            }
        }
        if observed_verified == 0 {
            return Err(MpckError::ReplayVerificationFailed(String::from(
                "0 ObservedVerified outcomes (Predicted/self-test outcomes do not qualify)",
            )));
        }
        let coverage = (observed_verified as f64) / (total as f64);
        let accuracy = (verified_hits as f64) / (observed_verified as f64);
        if coverage < manifest.scorecard_ref.min_labeled_coverage {
            return Err(MpckError::ReplayVerificationFailed(format!(
                "ObservedVerified coverage {:.3} < required {:.3}",
                coverage, manifest.scorecard_ref.min_labeled_coverage
            )));
        }
        if accuracy < manifest.scorecard_ref.min_accuracy {
            return Err(MpckError::ReplayVerificationFailed(format!(
                "ObservedVerified accuracy {:.3} < required {:.3}",
                accuracy, manifest.scorecard_ref.min_accuracy
            )));
        }

        Ok(MpckReader {
            bytes: self.bytes,
            header: self.header,
            manifest: self.manifest,
            blocks: self.blocks,
            effective_capabilities: self.effective_capabilities,
            _stage: PhantomData,
        })
    }
}

impl MpckReader<ReplayVerified> {
    /// Stage 5: Verifies explicit human/coordinator admission in `audit.admission_record` and
    /// checks `expected_review_digest` (when provided) plus `Approved` overlay review status.
    pub fn verify_admission(
        self,
        expected_review_digest: Option<&str>,
    ) -> Result<MpckReader<Admitted>, MpckError> {
        let Some(blocks) = self.blocks.as_ref() else {
            return Err(MpckError::AdmissionVerificationFailed(String::from(
                "missing parsed blocks",
            )));
        };
        let Some(adm) = blocks.audit.admission_record.as_ref() else {
            return Err(MpckError::AdmissionVerificationFailed(String::from(
                "audit block has no human/coordinator MpckAdmissionRecord",
            )));
        };
        if adm.reviewer_id.trim().is_empty() || adm.review_digest_sha256.len() != 64 {
            return Err(MpckError::AdmissionVerificationFailed(String::from(
                "admission record missing reviewer_id or 64-char review_digest_sha256",
            )));
        }
        if let Some(expected) = expected_review_digest {
            if !adm.review_digest_sha256.eq_ignore_ascii_case(expected) {
                return Err(MpckError::AdmissionVerificationFailed(format!(
                    "review_digest_sha256 '{}' != expected '{expected}'",
                    adm.review_digest_sha256
                )));
            }
        }
        if blocks
            .overlay
            .reviewer_decisions
            .iter()
            .any(|d| d.disposition != ReviewDisposition::Approved)
        {
            return Err(MpckError::UnapprovedOverlayHunks(String::from(
                "cannot admit pack while unapproved overlay decisions remain",
            )));
        }

        Ok(MpckReader {
            bytes: self.bytes,
            header: self.header,
            manifest: self.manifest,
            blocks: self.blocks,
            effective_capabilities: self.effective_capabilities,
            _stage: PhantomData,
        })
    }
}

impl MpckReader<Admitted> {
    /// Stage 6: Transitions an [`Admitted`] pack into host-selectable [`Active`] read-only mode.
    /// Note: [`Active`] still grants **zero** input actuation authority (`can_self_enable_play() == false`).
    #[must_use]
    pub fn activate_read_only(self) -> MpckReader<Active> {
        MpckReader {
            bytes: self.bytes,
            header: self.header,
            manifest: self.manifest,
            blocks: self.blocks,
            effective_capabilities: self.effective_capabilities,
            _stage: PhantomData,
        }
    }
}

impl MpckReader<Active> {
    /// Invariant: an `.mpck` cartridge can **never** self-enable `Play` input dispatch.
    #[inline]
    #[must_use]
    pub const fn can_self_enable_play(&self) -> bool {
        false
    }

    /// Effective capability intersection (`requested ∩ granted ∩ PermissionPolicy::Allow`).
    #[must_use]
    pub fn effective_capabilities(&self) -> &[String] {
        &self.effective_capabilities
    }

    /// Borrows the verified [`MpckManifest`].
    #[must_use]
    pub fn manifest(&self) -> Option<&MpckManifest> {
        self.manifest.as_ref()
    }

    /// Borrows the verified [`MpckIdentityBlock`].
    #[must_use]
    pub fn identity(&self) -> Option<&MpckIdentityBlock> {
        self.blocks.as_ref().map(|b| &b.identity)
    }

    /// Borrows the verified [`MpckFrozenBlock`].
    #[must_use]
    pub fn frozen(&self) -> Option<&MpckFrozenBlock> {
        self.blocks.as_ref().map(|b| &b.frozen)
    }

    /// Borrows the verified [`MpckOverlayBlock`].
    #[must_use]
    pub fn overlay(&self) -> Option<&MpckOverlayBlock> {
        self.blocks.as_ref().map(|b| &b.overlay)
    }

    /// Borrows the verified [`MpckRoutinesBlock`].
    #[must_use]
    pub fn routines(&self) -> Option<&MpckRoutinesBlock> {
        self.blocks.as_ref().map(|b| &b.routines)
    }

    /// Borrows the verified [`MpckEvidenceBlock`].
    #[must_use]
    pub fn evidence(&self) -> Option<&MpckEvidenceBlock> {
        self.blocks.as_ref().map(|b| &b.evidence)
    }

    /// Borrows the verified [`MpckAuditBlock`].
    #[must_use]
    pub fn audit(&self) -> Option<&MpckAuditBlock> {
        self.blocks.as_ref().map(|b| &b.audit)
    }
}

/// Structured inspection summary returned by report-first `mpck inspect` / `mpck verify`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MpckInspectionReport {
    /// Cartridge identifier.
    pub pack_id: String,
    /// Target workspace slug.
    pub game_id: String,
    /// Pack revision string.
    pub pack_revision: String,
    /// Pinned build fingerprint.
    pub build_fingerprint: String,
    /// Declared qualification state.
    pub qualification_state: MpckQualificationState,
    /// Declared runtime tier.
    pub runtime_tier: MpckRuntimeTier,
    /// Total file size in bytes.
    pub total_file_len: u64,
    /// Hex SHA-256 of the 256-byte canonical header.
    pub header_sha256_hex: String,
    /// Hex SHA-256 of the JSON manifest.
    pub manifest_sha256_hex: String,
    /// Per-block `(id, length, sha256)` table.
    pub blocks: Vec<MpckBlockEntry>,
    /// Terminal audit `.tip` SHA-256.
    pub audit_tip_sha256: String,
    /// Whether an explicit human `MpckAdmissionRecord` is present.
    pub has_admission_record: bool,
}

/// Inspects an `.mpck` buffer through `IntegrityVerified` + `SchemaVerified` without granting capabilities.
pub fn inspect_mpck_bytes(bytes: &[u8]) -> Result<MpckInspectionReport, MpckError> {
    let integrity = MpckReader::from_bytes(bytes.to_vec()).verify_integrity()?;
    let hdr_hex = integrity
        .header()
        .map(|h| sha256_hex(&h.to_le_bytes()[0xB8..0xD8]))
        .unwrap_or_default();
    let _ = hdr_hex;
    let header_sha_hex = integrity
        .header()
        .map(|h| hex_encode_32(&h.header_sha256))
        .unwrap_or_default();
    let manifest_sha_hex = integrity
        .header()
        .map(|h| hex_encode_32(&h.manifest_sha256))
        .unwrap_or_default();
    let schema = integrity.verify_schema()?;
    let Some(m) = schema.manifest() else {
        return Err(MpckError::HeaderManifestMismatch(String::from(
            "missing manifest",
        )));
    };
    let (audit_tip, has_adm) = schema
        .audit_block()
        .map(|a| (a.audit_tip_sha256.clone(), a.admission_record.is_some()))
        .unwrap_or_default();

    Ok(MpckInspectionReport {
        pack_id: m.pack_id.clone(),
        game_id: m.game_id.clone(),
        pack_revision: m.pack_revision.clone(),
        build_fingerprint: m.build_fingerprint.clone(),
        qualification_state: m.qualification_state,
        runtime_tier: m.runtime_tier,
        total_file_len: bytes.len() as u64,
        header_sha256_hex: header_sha_hex,
        manifest_sha256_hex: manifest_sha_hex,
        blocks: m.blocks.clone(),
        audit_tip_sha256: audit_tip,
        has_admission_record: has_adm,
    })
}

/// Block-by-block comparison report between two `.mpck` cartridges (`mpck diff`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MpckDiffReport {
    /// Left `pack_id` + `pack_revision`.
    pub left_pack: String,
    /// Right `pack_id` + `pack_revision`.
    pub right_pack: String,
    /// Whether `identity` block SHA-256 changed.
    pub identity_changed: bool,
    /// Whether `frozen` block SHA-256 changed.
    pub frozen_changed: bool,
    /// Whether `overlay` block SHA-256 changed.
    pub overlay_changed: bool,
    /// Whether `routines` block SHA-256 changed.
    pub routines_changed: bool,
    /// Whether `evidence` block SHA-256 changed.
    pub evidence_changed: bool,
    /// Whether `audit` block SHA-256 or `.tip` changed.
    pub audit_changed: bool,
    /// Capabilities added in `right` relative to `left`.
    pub added_requested_capabilities: Vec<String>,
    /// Capabilities removed in `right` relative to `left`.
    pub removed_requested_capabilities: Vec<String>,
    /// Change in `audit_tip_sha256` (`(left_tip, right_tip)`).
    pub audit_tip_delta: (String, String),
}

/// Compares two integrity- and schema-verified `.mpck` buffers across all 6 blocks.
pub fn diff_mpck_bytes(left: &[u8], right: &[u8]) -> Result<MpckDiffReport, MpckError> {
    let l_schema = MpckReader::from_bytes(left.to_vec())
        .verify_integrity()?
        .verify_schema()?;
    let r_schema = MpckReader::from_bytes(right.to_vec())
        .verify_integrity()?
        .verify_schema()?;
    let (Some(lm), Some(rm)) = (l_schema.manifest(), r_schema.manifest()) else {
        return Err(MpckError::HeaderManifestMismatch(String::from(
            "missing manifest",
        )));
    };
    let l_set: BTreeSet<String> = lm.requested_capabilities.iter().cloned().collect();
    let r_set: BTreeSet<String> = rm.requested_capabilities.iter().cloned().collect();
    let added: Vec<String> = r_set.difference(&l_set).cloned().collect();
    let removed: Vec<String> = l_set.difference(&r_set).cloned().collect();
    let l_tip = l_schema
        .audit_block()
        .map(|a| a.audit_tip_sha256.clone())
        .unwrap_or_default();
    let r_tip = r_schema
        .audit_block()
        .map(|a| a.audit_tip_sha256.clone())
        .unwrap_or_default();

    Ok(MpckDiffReport {
        left_pack: format!("{}@{}", lm.pack_id, lm.pack_revision),
        right_pack: format!("{}@{}", rm.pack_id, rm.pack_revision),
        identity_changed: lm.blocks[0].sha256 != rm.blocks[0].sha256,
        frozen_changed: lm.blocks[1].sha256 != rm.blocks[1].sha256,
        overlay_changed: lm.blocks[2].sha256 != rm.blocks[2].sha256,
        routines_changed: lm.blocks[3].sha256 != rm.blocks[3].sha256,
        evidence_changed: lm.blocks[4].sha256 != rm.blocks[4].sha256,
        audit_changed: lm.blocks[5].sha256 != rm.blocks[5].sha256 || l_tip != r_tip,
        added_requested_capabilities: added,
        removed_requested_capabilities: removed,
        audit_tip_delta: (l_tip, r_tip),
    })
}

fn hex_encode_32(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision_record::{CandidateActionFeatures, DecisionOutcomeRecord};

    fn sample_valid_pack_input() -> MpckPackInput {
        let mut weights = BTreeMap::new();
        weights.insert(String::from("damage_per_pip"), 1.25);

        let rec = DecisionRecord {
            schema_version: 1,
            decision_id: String::from("dec-1"),
            game_id: String::from("w101"),
            snapshot_revision: 10,
            pack_revision: String::from("w101-v1.4.0"),
            candidates: alloc::vec![CandidateActionFeatures {
                action_id: String::from("cast.meteor"),
                target_id: None,
                eligible: true,
                ineligibility_reason: None,
                features: BTreeMap::new(),
                predicted_score: 9.5,
            }],
            weights: weights.clone(),
            recommended_action_id: Some(String::from("cast.meteor")),
            actual_action_id: Some(String::from("cast.meteor")),
            was_user_override: false,
            outcome: Some(DecisionOutcomeRecord {
                action_id: String::from("cast.meteor"),
                label: OutcomeLabel::ObservedVerified,
                succeeded: Some(true),
                summary: String::from("round cleared"),
            }),
            evidence_chain: Some(EvidenceChain {
                observation_id: String::from("obs-1"),
                fact_revision: 10,
                proposal_id: String::from("prop-1"),
                receipt_id: String::from("rcpt-1"),
                outcome_id: Some(String::from("out-1")),
                trace_id: None,
            }),
        };

        let review_hex = sha256_hex(b"reviewed-w101-quest-core-v1");
        MpckPackInput {
            pack_id: String::from("w101-quest-core"),
            capability_flags: 0b0011,
            qualification_state: MpckQualificationState::Admitted,
            runtime_tier: MpckRuntimeTier::Observe,
            requested_capabilities: alloc::vec![
                String::from("skeleton_read"),
                String::from("fact_publish"),
            ],
            granted_capabilities: alloc::vec![
                String::from("skeleton_read"),
                String::from("fact_publish"),
                String::from("propose_only"),
            ],
            external_blobs: Vec::new(),
            scorecard_ref: MpckScorecardRef {
                sha256: sha256_hex(b"scorecard-v1"),
                min_labeled_coverage: 0.5,
                min_accuracy: 0.95,
            },
            identity: MpckIdentityBlock {
                game_id: String::from("w101"),
                pack_revision: String::from("w101-v1.4.0"),
                archetype: String::from("turn-based-rpg"),
                engine_compat: String::from("0.1.0"),
                build_fingerprint: sha256_hex(b"WizardGraphicalClient-r790258"),
                inherits_skills: alloc::vec![String::from("skill.hud.ocr_prompts")],
                keep_out_semantics: alloc::vec![
                    String::from("crown_shop_purchase"),
                    String::from("volume_change"),
                ],
                default_reversibility: CardReversibility::Reversible,
            },
            frozen: MpckFrozenBlock {
                evaluator_ids: alloc::vec![String::from("w101.combat_turn_evaluator")],
                rule_weights: weights,
                manifest_schema_version: 1,
                template_hashes: BTreeMap::new(),
            },
            overlay: MpckOverlayBlock {
                candidate_patch_set_digest: Some(sha256_hex(b"patch-set-1")),
                calibration_overrides: BTreeMap::new(),
                adaptation_weights: BTreeMap::new(),
                reviewer_decisions: alloc::vec![MpckOverlayReviewRecord {
                    item_id: String::from("hunk-0"),
                    reviewer: String::from("coordinator"),
                    disposition: ReviewDisposition::Approved,
                }],
            },
            routines: MpckRoutinesBlock {
                routine_graphs: Vec::new(),
                subdecks: alloc::vec![String::from("subdeck.combat_aoe")],
                fact_definitions: alloc::vec![String::from("vital.health_ratio")],
                affordance_rules: alloc::vec![String::from("card.meteor.castable")],
                postconditions: BTreeMap::new(),
                build_specs: Vec::new(),
                data_table_digests: BTreeMap::new(),
            },
            evidence: MpckEvidenceBlock {
                decision_samples: alloc::vec![rec],
                evidence_chains: alloc::vec![EvidenceChain {
                    observation_id: String::from("obs-1"),
                    fact_revision: 10,
                    proposal_id: String::from("prop-1"),
                    receipt_id: String::from("rcpt-1"),
                    outcome_id: Some(String::from("out-1")),
                    trace_id: None,
                }],
                scorecard: MpckScorecardSummary {
                    total_samples: 1,
                    observed_verified_samples: 1,
                    verified_accuracy: 1.0,
                    ablation_tags: alloc::vec![String::from("baseline")],
                },
            },
            audit: MpckAuditBlock {
                audit_tip_sha256: sha256_hex(b"tip-1"),
                audit_record_count: 12,
                source_trace_digests: alloc::vec![sha256_hex(b"trace-1")],
                generator_identity: String::from("maelstrom-mpck-compiler/v1"),
                created_at_utc: String::from("2026-12-01T18:00:00Z"),
                admission_record: Some(MpckAdmissionRecord {
                    reviewer_id: String::from("aarogaming"),
                    review_digest_sha256: review_hex,
                    admitted_at_utc: String::from("2026-12-01T18:05:00Z"),
                    notes: String::from("Offline replay scorecard passed"),
                }),
            },
        }
    }

    #[test]
    fn mpck_7_stage_typestate_roundtrip_and_tamper_rejection() {
        let input = sample_valid_pack_input();
        let review_hex = sha256_hex(b"reviewed-w101-quest-core-v1");
        let bytes = MpckWriter::pack(&input).expect("pack valid mpck");
        assert!(bytes.len() > 256);

        let mut policy = PermissionPolicy::new();
        policy
            .add_rule_str("allow human skeleton_read")
            .expect("rule 1");
        policy
            .add_rule_str("allow human fact_publish")
            .expect("rule 2");

        let active = MpckReader::from_bytes(bytes.clone())
            .verify_integrity()
            .expect("stage 1 integrity")
            .verify_schema()
            .expect("stage 2 schema")
            .verify_capabilities(&PermissionActor::Human, &policy)
            .expect("stage 3 capabilities")
            .verify_replay()
            .expect("stage 4 replay")
            .verify_admission(Some(&review_hex))
            .expect("stage 5 admission")
            .activate_read_only();

        assert!(!active.can_self_enable_play());
        assert_eq!(active.effective_capabilities().len(), 2);
        assert_eq!(active.identity().map(|i| i.game_id.as_str()), Some("w101"));

        // Single-bit payload flip fails closed at Stage 1 IntegrityVerified!
        let mut tampered = bytes.clone();
        let last = tampered.len() - 5;
        tampered[last] ^= 0x01;
        assert!(matches!(
            MpckReader::from_bytes(tampered).verify_integrity(),
            Err(MpckError::BlockDigestMismatch { .. })
        ));
    }

    #[test]
    fn mpck_enforces_floor_denial_no_raw_frozen_tokens_and_diff_report() {
        let mut bad_frozen = sample_valid_pack_input();
        bad_frozen
            .frozen
            .evaluator_ids
            .push(String::from("SendInput_VK_SPACE"));
        let bad_bytes = MpckWriter::pack(&bad_frozen).expect("pack");
        let err = MpckReader::from_bytes(bad_bytes)
            .verify_integrity()
            .expect("integrity ok")
            .verify_schema()
            .expect_err("raw token in frozen must fail");
        assert!(matches!(err, MpckError::RawInputTokenInFrozenBlock(_)));

        // Floor-denied capability (`crown_shop_purchase`) is rejected even if listed in granted!
        let mut floor_bad = sample_valid_pack_input();
        floor_bad
            .requested_capabilities
            .push(String::from("crown_shop_purchase"));
        floor_bad
            .granted_capabilities
            .push(String::from("crown_shop_purchase"));
        let floor_bytes = MpckWriter::pack(&floor_bad).expect("pack");
        let cap_err = MpckReader::from_bytes(floor_bytes)
            .verify_integrity()
            .expect("integrity")
            .verify_schema()
            .expect("schema")
            .verify_capabilities(&PermissionActor::Human, &PermissionPolicy::new())
            .expect_err("floor denied");
        assert_eq!(
            cap_err,
            MpckError::FloorDeniedCapability(String::from("crown_shop_purchase"))
        );

        // Diff report pinpoints exact changed block (`routines` + `audit`).
        let left = MpckWriter::pack(&sample_valid_pack_input()).expect("left");
        let mut right_in = sample_valid_pack_input();
        right_in.identity.pack_revision = String::from("w101-v1.5.0");
        right_in
            .routines
            .subdecks
            .push(String::from("subdeck.pet_dance"));
        right_in.audit.audit_tip_sha256 = sha256_hex(b"tip-2");
        let right = MpckWriter::pack(&right_in).expect("right");
        let diff = diff_mpck_bytes(&left, &right).expect("diff");
        assert!(diff.identity_changed);
        assert!(!diff.frozen_changed);
        assert!(diff.routines_changed);
        assert!(diff.audit_changed);
    }
}
