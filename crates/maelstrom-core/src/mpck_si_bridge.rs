#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `mpck_si_bridge`: Strict one-way converter from Aaroneous `SINT` v3 (`.si`) cartridges into
//! Maelstrom `Candidate` `.mpck` containers + privileged-opcode sidecar auditor
//! (`PROP-MPCK-CARTRIDGE-01`, Build 4 & Build 5 guardrails).
//!
//! # Security & Provenance Guardrails Over Upstream `.si`
//! 1. **Converter, Never Importer:** Zero dependency on `si_format` or `bytemuck`; `.si`'s
//!    placeholder `execute_tick()` semantics are never imported into Maelstrom.
//! 2. **Reject `v2`/`v3` Ambiguity:** Only canonical `SINT` format version `3` (`64`-byte header,
//!    64-byte aligned Block 1, non-overlapping Blocks 1..3) is accepted; version `2` or malformed
//!    block ranges fail closed.
//! 3. **Self-Test Flags Are Not Evidence:** Upstream `zero_allocation_verified` / `self_test`
//!    claims are stripped and logged as `stripped_self_test_claims = true`. Every converted `.mpck`
//!    starts strictly at [`MpckQualificationState::Candidate`] / [`MpckRuntimeTier::Observe`] with
//!    `0` `ObservedVerified` replay samples and [`ReviewDisposition::NeedsChanges`] on Block 2
//!    adaptation deltas.
//! 4. **Explicit Capability Intersection:** Upstream `.si` loaders granted all capability bits;
//!    [`convert_si_v3_to_mpck`] requires an explicit [`SiConversionPolicy`], rejects
//!    [`FLOOR_DENIED_ACTIONS`], and intersects `requested_capabilities ∩ host_granted_capabilities`.
//! 5. **External Weights Only:** Block 1 SSM weights are never embedded inside `.mpck` v1; instead
//!    their SHA-256 is recorded as an external sidecar [`MpckExternalBlobRef`].

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.cartridge.si-convert",
        inputs: &["si-bytes", "conversion-policy"],
        outputs: &["candidate-package", "audit"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::card_stack::CardReversibility;
use crate::mpck::{
    MpckAuditBlock, MpckEvidenceBlock, MpckExternalBlobRef, MpckFrozenBlock, MpckIdentityBlock,
    MpckOverlayBlock, MpckOverlayReviewRecord, MpckPackInput, MpckQualificationState,
    MpckRoutinesBlock, MpckRuntimeTier, MpckScorecardRef, MpckScorecardSummary, MpckWriter,
};
use crate::permission_floor::FLOOR_DENIED_ACTIONS;
use crate::virtual_patch::{sha256_hex, ReviewDisposition};

/// 4-byte ASCII magic (`"SINT"`) of Aaroneous `.si` cartridges.
pub const SI_MAGIC: [u8; 4] = *b"SINT";

/// Only canonical `SINT` v3 (`3`) is accepted; `v2` is rejected to prevent layout ambiguity.
pub const SI_CANONICAL_VERSION: u16 = 3;

/// Fixed byte size (`64`) of the `SINT` v3 header.
pub const SI_HEADER_SIZE: u16 = 64;

/// Required 64-byte alignment of `SINT` v3 Block 1 (frozen SSM weights).
pub const SI_BLOCK1_ALIGNMENT: u64 = 64;

/// Parsed 64-byte `SINT` v3 header (`0x00..0x40`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiV3Header {
    /// Tier/capability bitmask at `0x08` (treated as untrusted hint only).
    pub tier_capability_flags: u32,
    /// 32-bit FNV-1a or CRC32 payload checksum at `0x0C`.
    pub payload_checksum: u32,
    /// Block 1 (`frozen SSM weights`) offset (`64`-byte aligned).
    pub block1_offset: u64,
    /// Block 1 byte length.
    pub block1_len: u64,
    /// Block 2 (`LoRA adaptation`) offset.
    pub block2_offset: u64,
    /// Block 2 byte length.
    pub block2_len: u64,
    /// Block 3 (`episodic skill stack`) offset.
    pub block3_offset: u64,
    /// Block 3 byte length.
    pub block3_len: u64,
}

/// Fail-closed errors returned by [`convert_si_v3_to_mpck`] and [`audit_native_code_slice`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiBridgeError {
    /// Input buffer shorter than 64-byte `SINT` header.
    TruncatedHeader(usize),
    /// Magic bytes were not `b"SINT"`.
    BadMagic([u8; 4]),
    /// Rejected legacy `v2` or unknown `.si` version (`!= 3`).
    AmbiguousOrUnsupportedVersion(u16),
    /// Header size field was not `64`.
    InvalidHeaderSize(u16),
    /// Block offsets/lengths overflowed, overlapped, broke 64-byte Block-1 alignment, or exceeded EOF.
    InvalidBlockGeometry(String),
    /// Payload checksum matched neither FNV-1a 32-bit nor IEEE CRC32.
    PayloadChecksumMismatch {
        /// Checksum declared in `.si` header `0x0C`.
        declared: u32,
        /// Computed 32-bit FNV-1a over `bytes[64..]`.
        fnv1a: u32,
        /// Computed IEEE CRC32 over `bytes[64..]`.
        crc32: u32,
    },
    /// Conversion policy attempted to request or grant a [`FLOOR_DENIED_ACTIONS`] capability.
    FloorDeniedCapability(String),
    /// Conversion policy left `effective_capabilities` empty when `requested_capabilities` was non-empty.
    CapabilityIntersectionFailed(String),
    /// Sidecar native code slice contained a prohibited privileged or debug instruction.
    ProhibitedOpcodeDetected {
        /// Architecture (`"x86_64"` or `"aarch64"`).
        arch: &'static str,
        /// Byte offset of the prohibited instruction.
        offset: usize,
        /// Mnemonic description (`"syscall"`, `"SVC"`, etc.).
        mnemonic: &'static str,
    },
    /// Downstream `.mpck` container packing error.
    MpckPackFailed(String),
}

/// Explicit host-owned policy governing how an untrusted `.si` v3 file maps into a `Candidate` `.mpck`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiConversionPolicy {
    /// Target Maelstrom `pack_id` (`"dodge-si-candidate"`).
    pub pack_id: String,
    /// Target Maelstrom `game_id` (`"dodge"`).
    pub game_id: String,
    /// Pack revision tag (`"0.1.0-si-conv"`).
    pub pack_revision: String,
    /// Control archetype (`"2d-arcade"`, `"3d-action"`).
    pub archetype: String,
    /// Relative external sidecar path where Block 1 frozen weights will be stored (`"sidecars/base.si_b1"`).
    pub external_weights_rel_path: String,
    /// SPDX license of the external weights (`"Apache-2.0"`).
    pub weights_license_spdx: String,
    /// Capabilities requested for the converted pack.
    pub requested_capabilities: Vec<String>,
    /// Capabilities explicitly granted by the Maelstrom host/coordinator (intersected with requested).
    pub host_granted_capabilities: Vec<String>,
    /// Keep-out semantic rules bound into the resulting `.mpck`.
    pub keep_out_semantics: Vec<String>,
    /// ISO-8601 UTC timestamp supplied by caller.
    pub created_at_utc: String,
}

/// Report returned alongside converted `.mpck` bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiConversionReport {
    /// Source `.si` full-file SHA-256 hex digest.
    pub source_si_sha256: String,
    /// Block 1 frozen weights SHA-256 hex digest (referenced externally, not embedded).
    pub block1_weights_sha256: String,
    /// Block 2 adaptation delta SHA-256 hex digest (marked `NeedsChanges` until human review).
    pub block2_adaptation_sha256: String,
    /// Block 3 episodic skills SHA-256 hex digest.
    pub block3_skills_sha256: String,
    /// Intersected capabilities retained in the `.mpck` manifest.
    pub intersected_capabilities: Vec<String>,
    /// `true` when unmeasured `.si` `zero_allocation_verified` / `self_test` flags were detected & stripped.
    pub stripped_self_test_claims: bool,
    /// Resulting `.mpck` qualification state (always `Candidate`).
    pub resulting_qualification: MpckQualificationState,
}

/// hot_path
///
/// Computes 32-bit FNV-1a checksum matching `crates/si_format/src/verify.rs`.
#[must_use]
pub const fn fnv1a_32(data: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    let mut i = 0usize;
    while i < data.len() {
        hash ^= data[i] as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        i += 1;
    }
    hash
}

/// hot_path
///
/// Computes standard IEEE 802.3 CRC32 (`0xEDB8_8320`) checksum over `data`.
#[must_use]
pub const fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    let mut i = 0usize;
    while i < data.len() {
        crc ^= data[i] as u32;
        let mut bit = 0usize;
        while bit < 8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            bit += 1;
        }
        i += 1;
    }
    !crc
}

/// Parses and validates a 64-byte `SINT` v3 header and its 3 block ranges against `si_bytes`.
pub fn parse_and_verify_si_v3(si_bytes: &[u8]) -> Result<SiV3Header, SiBridgeError> {
    if si_bytes.len() < usize::from(SI_HEADER_SIZE) {
        return Err(SiBridgeError::TruncatedHeader(si_bytes.len()));
    }
    let mut magic = [0u8; 4];
    magic.copy_from_slice(&si_bytes[0x00..0x04]);
    if magic != SI_MAGIC {
        return Err(SiBridgeError::BadMagic(magic));
    }
    let version = u16::from_le_bytes([si_bytes[0x04], si_bytes[0x05]]);
    if version != SI_CANONICAL_VERSION {
        return Err(SiBridgeError::AmbiguousOrUnsupportedVersion(version));
    }
    let header_size = u16::from_le_bytes([si_bytes[0x06], si_bytes[0x07]]);
    if header_size != SI_HEADER_SIZE {
        return Err(SiBridgeError::InvalidHeaderSize(header_size));
    }
    let tier_capability_flags = u32::from_le_bytes([
        si_bytes[0x08],
        si_bytes[0x09],
        si_bytes[0x0A],
        si_bytes[0x0B],
    ]);
    let payload_checksum = u32::from_le_bytes([
        si_bytes[0x0C],
        si_bytes[0x0D],
        si_bytes[0x0E],
        si_bytes[0x0F],
    ]);

    let read_u64 = |off: usize| -> u64 {
        u64::from_le_bytes([
            si_bytes[off],
            si_bytes[off + 1],
            si_bytes[off + 2],
            si_bytes[off + 3],
            si_bytes[off + 4],
            si_bytes[off + 5],
            si_bytes[off + 6],
            si_bytes[off + 7],
        ])
    };
    let b1_off = read_u64(0x10);
    let b1_len = read_u64(0x18);
    let b2_off = read_u64(0x20);
    let b2_len = read_u64(0x28);
    let b3_off = read_u64(0x30);
    let b3_len = read_u64(0x38);

    if b1_off < u64::from(SI_HEADER_SIZE) || (b1_off % SI_BLOCK1_ALIGNMENT) != 0 {
        return Err(SiBridgeError::InvalidBlockGeometry(format!(
            "block1_offset {b1_off} must be >= 64 and 64-byte aligned"
        )));
    }
    let b1_end = b1_off
        .checked_add(b1_len)
        .ok_or_else(|| SiBridgeError::InvalidBlockGeometry(String::from("block1 overflow")))?;
    let b2_end = b2_off
        .checked_add(b2_len)
        .ok_or_else(|| SiBridgeError::InvalidBlockGeometry(String::from("block2 overflow")))?;
    let b3_end = b3_off
        .checked_add(b3_len)
        .ok_or_else(|| SiBridgeError::InvalidBlockGeometry(String::from("block3 overflow")))?;

    if b2_off < b1_end || b3_off < b2_end || b3_end > si_bytes.len() as u64 {
        return Err(SiBridgeError::InvalidBlockGeometry(format!(
            "blocks out of order or past EOF (b1={b1_off}..{b1_end}, b2={b2_off}..{b2_end}, b3={b3_off}..{b3_end}, len={})",
            si_bytes.len()
        )));
    }

    let payload = &si_bytes[usize::from(SI_HEADER_SIZE)..];
    let fnv = fnv1a_32(payload);
    let crc = crc32_ieee(payload);
    if payload_checksum != fnv && payload_checksum != crc {
        return Err(SiBridgeError::PayloadChecksumMismatch {
            declared: payload_checksum,
            fnv1a: fnv,
            crc32: crc,
        });
    }

    Ok(SiV3Header {
        tier_capability_flags,
        payload_checksum,
        block1_offset: b1_off,
        block1_len: b1_len,
        block2_offset: b2_off,
        block2_len: b2_len,
        block3_offset: b3_off,
        block3_len: b3_len,
    })
}

/// Converts a verified `SINT` v3 byte buffer into a Maelstrom `Candidate` `.mpck` v1 container.
pub fn convert_si_v3_to_mpck(
    si_bytes: &[u8],
    policy: &SiConversionPolicy,
) -> Result<(Vec<u8>, SiConversionReport), SiBridgeError> {
    let hdr = parse_and_verify_si_v3(si_bytes)?;

    for cap in policy
        .requested_capabilities
        .iter()
        .chain(policy.host_granted_capabilities.iter())
    {
        if FLOOR_DENIED_ACTIONS.contains(&cap.as_str()) {
            return Err(SiBridgeError::FloorDeniedCapability(cap.clone()));
        }
    }

    let granted_set: BTreeSet<&str> = policy
        .host_granted_capabilities
        .iter()
        .map(String::as_str)
        .collect();
    let mut intersected = Vec::new();
    for req in &policy.requested_capabilities {
        if !granted_set.contains(req.as_str()) {
            return Err(SiBridgeError::CapabilityIntersectionFailed(format!(
                "requested capability '{req}' not present in host_granted_capabilities"
            )));
        }
        intersected.push(req.clone());
    }

    let b1 = &si_bytes[hdr.block1_offset as usize..(hdr.block1_offset + hdr.block1_len) as usize];
    let b2 = &si_bytes[hdr.block2_offset as usize..(hdr.block2_offset + hdr.block2_len) as usize];
    let b3 = &si_bytes[hdr.block3_offset as usize..(hdr.block3_offset + hdr.block3_len) as usize];

    let source_sha = sha256_hex(si_bytes);
    let b1_sha = sha256_hex(b1);
    let b2_sha = sha256_hex(b2);
    let b3_sha = sha256_hex(b3);

    // Detect & strip upstream self-test / zero_allocation_verified markers so they never masquerade as evidence.
    let contains_self_test_claim = [b1, b2, b3].iter().any(|slice| {
        core::str::from_utf8(slice)
            .is_ok_and(|s| s.contains("zero_allocation_verified") || s.contains("self_test"))
    });

    let mut template_hashes = BTreeMap::new();
    template_hashes.insert(String::from("si_v3.block1_ssm_sha256"), b1_sha.clone());

    let mut adapt_overrides = BTreeMap::new();
    adapt_overrides.insert(String::from("si_v3.block2_lora_sha256"), b2_sha.clone());
    adapt_overrides.insert(
        String::from("si_v3.tier_hint_mask"),
        format!("0x{:08X}", hdr.tier_capability_flags),
    );

    let mut overlay_weights = BTreeMap::new();
    if !b2.is_empty() {
        overlay_weights.insert(String::from("si_v3.lora_norm_indicator"), 1.0);
    }

    let mut postconditions = BTreeMap::new();
    postconditions.insert(
        String::from("si_v3.episodic_skill_stack"),
        format!("requires_maelstrom_postcondition_binding:{b3_sha}"),
    );

    let pack_input = MpckPackInput {
        pack_id: policy.pack_id.clone(),
        capability_flags: 0,
        // Strictly Candidate + Observe: a converted .si can never self-promote!
        qualification_state: MpckQualificationState::Candidate,
        runtime_tier: MpckRuntimeTier::Observe,
        requested_capabilities: intersected.clone(),
        granted_capabilities: policy.host_granted_capabilities.clone(),
        external_blobs: alloc::vec![MpckExternalBlobRef {
            blob_id: String::from("si_v3.frozen_ssm_weights"),
            relative_path: policy.external_weights_rel_path.clone(),
            sha256: b1_sha.clone(),
            license_spdx: policy.weights_license_spdx.clone(),
        }],
        scorecard_ref: MpckScorecardRef {
            sha256: sha256_hex(b"pending-maelstrom-replay-scorecard"),
            min_labeled_coverage: 0.5,
            min_accuracy: 0.95,
        },
        identity: MpckIdentityBlock {
            game_id: policy.game_id.clone(),
            pack_revision: policy.pack_revision.clone(),
            archetype: policy.archetype.clone(),
            engine_compat: String::from("0.1.0"),
            build_fingerprint: String::from("auto"),
            inherits_skills: Vec::new(),
            keep_out_semantics: policy.keep_out_semantics.clone(),
            default_reversibility: CardReversibility::Reversible,
        },
        frozen: MpckFrozenBlock {
            evaluator_ids: alloc::vec![String::from("si_v3.frozen_ssm_sidecar_hint")],
            rule_weights: BTreeMap::new(),
            manifest_schema_version: 1,
            template_hashes,
        },
        overlay: MpckOverlayBlock {
            candidate_patch_set_digest: None,
            calibration_overrides: adapt_overrides,
            adaptation_weights: overlay_weights,
            reviewer_decisions: alloc::vec![MpckOverlayReviewRecord {
                item_id: String::from("si_v3.block2_adaptation"),
                reviewer: String::from("pending_human_review"),
                disposition: ReviewDisposition::NeedsChanges,
            }],
        },
        routines: MpckRoutinesBlock {
            routine_graphs: Vec::new(),
            subdecks: alloc::vec![format!("si_v3.skill_stack:{b3_sha}")],
            fact_definitions: Vec::new(),
            affordance_rules: Vec::new(),
            postconditions,
            build_specs: Vec::new(),
            data_table_digests: BTreeMap::new(),
        },
        evidence: MpckEvidenceBlock {
            decision_samples: Vec::new(),
            evidence_chains: Vec::new(),
            scorecard: MpckScorecardSummary {
                total_samples: 0,
                observed_verified_samples: 0,
                verified_accuracy: 0.0,
                ablation_tags: Vec::new(),
            },
        },
        audit: MpckAuditBlock {
            audit_tip_sha256: source_sha.clone(),
            audit_record_count: 1,
            source_trace_digests: alloc::vec![source_sha.clone()],
            generator_identity: String::from("maelstrom-si-v3-bridge/v1"),
            created_at_utc: policy.created_at_utc.clone(),
            admission_record: None,
        },
    };

    let mpck_bytes = MpckWriter::pack(&pack_input)
        .map_err(|e| SiBridgeError::MpckPackFailed(format!("{e:?}")))?;

    Ok((
        mpck_bytes,
        SiConversionReport {
            source_si_sha256: source_sha,
            block1_weights_sha256: b1_sha,
            block2_adaptation_sha256: b2_sha,
            block3_skills_sha256: b3_sha,
            intersected_capabilities: intersected,
            stripped_self_test_claims: contains_self_test_claim,
            resulting_qualification: MpckQualificationState::Candidate,
        },
    ))
}

/// Target ISA for [`audit_native_code_slice`] sidecar bytecode/JIT scanning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeAuditArch {
    /// 64-bit x86 (`syscall`, `sysenter`, `int 0x80`, `cli`, `sti`, `hlt`, `wrmsr`).
    X86_64,
    /// 64-bit ARM (`SVC`, `HVC`, `SMC`, `BRK` 32-bit LE encodings).
    AArch64,
}

/// Scans an untrusted native sidecar code slice and rejects privileged/kernel/debug opcodes
/// (clean-room counterpart to `si_format::audit`).
pub fn audit_native_code_slice(arch: NativeAuditArch, code: &[u8]) -> Result<(), SiBridgeError> {
    match arch {
        NativeAuditArch::X86_64 => {
            let mut i = 0usize;
            while i < code.len() {
                let b = code[i];
                if b == 0xFA {
                    return Err(SiBridgeError::ProhibitedOpcodeDetected {
                        arch: "x86_64",
                        offset: i,
                        mnemonic: "cli",
                    });
                }
                if b == 0xFB {
                    return Err(SiBridgeError::ProhibitedOpcodeDetected {
                        arch: "x86_64",
                        offset: i,
                        mnemonic: "sti",
                    });
                }
                if b == 0xF4 {
                    return Err(SiBridgeError::ProhibitedOpcodeDetected {
                        arch: "x86_64",
                        offset: i,
                        mnemonic: "hlt",
                    });
                }
                if i + 1 < code.len() {
                    let b2 = code[i + 1];
                    if b == 0x0F && b2 == 0x05 {
                        return Err(SiBridgeError::ProhibitedOpcodeDetected {
                            arch: "x86_64",
                            offset: i,
                            mnemonic: "syscall",
                        });
                    }
                    if b == 0x0F && b2 == 0x34 {
                        return Err(SiBridgeError::ProhibitedOpcodeDetected {
                            arch: "x86_64",
                            offset: i,
                            mnemonic: "sysenter",
                        });
                    }
                    if b == 0x0F && b2 == 0x30 {
                        return Err(SiBridgeError::ProhibitedOpcodeDetected {
                            arch: "x86_64",
                            offset: i,
                            mnemonic: "wrmsr",
                        });
                    }
                    if b == 0xCD && b2 == 0x80 {
                        return Err(SiBridgeError::ProhibitedOpcodeDetected {
                            arch: "x86_64",
                            offset: i,
                            mnemonic: "int 0x80",
                        });
                    }
                }
                i += 1;
            }
            Ok(())
        }
        NativeAuditArch::AArch64 => {
            let mut i = 0usize;
            while i + 4 <= code.len() {
                let insn = u32::from_le_bytes([code[i], code[i + 1], code[i + 2], code[i + 3]]);
                // Exception generation family on AArch64:
                // SVC #imm16: 0xD4000001 (mask 0xFFE0001F)
                // HVC #imm16: 0xD4000002 (mask 0xFFE0001F)
                // SMC #imm16: 0xD4000003 (mask 0xFFE0001F)
                // BRK #imm16: 0xD4200000 (mask 0xFFE0001F)
                let masked = insn & 0xFFE0_001F;
                let mnemonic = match masked {
                    0xD400_0001 => Some("SVC"),
                    0xD400_0002 => Some("HVC"),
                    0xD400_0003 => Some("SMC"),
                    0xD420_0000 => Some("BRK"),
                    _ => None,
                };
                if let Some(m) = mnemonic {
                    return Err(SiBridgeError::ProhibitedOpcodeDetected {
                        arch: "aarch64",
                        offset: i,
                        mnemonic: m,
                    });
                }
                i += 4;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpck::MpckReader;
    use crate::permission_floor::{PermissionActor, PermissionPolicy};

    fn build_synthetic_si_bytes(version: u16, b1: &[u8], b2: &[u8], b3: &[u8]) -> Vec<u8> {
        let b1_off = 64u64;
        let b1_len = b1.len() as u64;
        let b2_off = b1_off + b1_len;
        let b2_len = b2.len() as u64;
        let b3_off = b2_off + b2_len;
        let b3_len = b3.len() as u64;

        let mut payload = Vec::new();
        payload.extend_from_slice(b1);
        payload.extend_from_slice(b2);
        payload.extend_from_slice(b3);
        let csum = fnv1a_32(&payload);

        let mut out = Vec::with_capacity(64 + payload.len());
        out.extend_from_slice(b"SINT");
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&64u16.to_le_bytes());
        out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes()); // Upstream all-bits-granted!
        out.extend_from_slice(&csum.to_le_bytes());
        out.extend_from_slice(&b1_off.to_le_bytes());
        out.extend_from_slice(&b1_len.to_le_bytes());
        out.extend_from_slice(&b2_off.to_le_bytes());
        out.extend_from_slice(&b2_len.to_le_bytes());
        out.extend_from_slice(&b3_off.to_le_bytes());
        out.extend_from_slice(&b3_len.to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    #[test]
    fn si_v3_converter_rejects_v2_strips_self_test_and_cannot_bypass_replay_or_admission() {
        let b1 = [0x11u8; 64];
        let b2 = br#"{"zero_allocation_verified":true,"self_test":true}"#;
        let b3 = b"skill_dag_v3";

        // Version 2 is rejected!
        let v2_bytes = build_synthetic_si_bytes(2, &b1, b2, b3);
        assert_eq!(
            parse_and_verify_si_v3(&v2_bytes),
            Err(SiBridgeError::AmbiguousOrUnsupportedVersion(2))
        );

        // Version 3 converts cleanly into a Candidate .mpck, stripping self-test claims!
        let v3_bytes = build_synthetic_si_bytes(3, &b1, b2, b3);
        let policy = SiConversionPolicy {
            pack_id: String::from("dodge-si"),
            game_id: String::from("dodge"),
            pack_revision: String::from("0.1.0-si"),
            archetype: String::from("2d-arcade"),
            external_weights_rel_path: String::from("sidecars/dodge.si_b1"),
            weights_license_spdx: String::from("Apache-2.0"),
            requested_capabilities: alloc::vec![String::from("skeleton_read")],
            host_granted_capabilities: alloc::vec![
                String::from("skeleton_read"),
                String::from("fact_publish"),
            ],
            keep_out_semantics: alloc::vec![String::from("volume_change")],
            created_at_utc: String::from("2026-12-01T21:00:00Z"),
        };

        let (mpck_bytes, report) = convert_si_v3_to_mpck(&v3_bytes, &policy).expect("convert v3");
        assert!(report.stripped_self_test_claims);
        assert_eq!(
            report.resulting_qualification,
            MpckQualificationState::Candidate
        );
        assert_eq!(
            report.intersected_capabilities,
            alloc::vec![String::from("skeleton_read")]
        );

        // Converted Candidate .mpck passes Integrity + Schema + Capability,
        // and MUST fail verify_replay() because `.si` self-test is NOT gameplay evidence!
        let mut perm = PermissionPolicy::new();
        perm.add_rule_str("allow human skeleton_read")
            .expect("allow rule");
        let cap_stage = MpckReader::from_bytes(mpck_bytes)
            .verify_integrity()
            .expect("integrity")
            .verify_schema()
            .expect("schema")
            .verify_capabilities(&PermissionActor::Human, &perm)
            .expect("capabilities");
        assert!(cap_stage.verify_replay().is_err());
    }

    #[test]
    fn native_opcode_auditor_rejects_x86_64_syscall_and_aarch64_svc() {
        assert!(audit_native_code_slice(NativeAuditArch::X86_64, &[0x90, 0xC3]).is_ok());
        assert_eq!(
            audit_native_code_slice(NativeAuditArch::X86_64, &[0x90, 0x0F, 0x05, 0xC3]),
            Err(SiBridgeError::ProhibitedOpcodeDetected {
                arch: "x86_64",
                offset: 1,
                mnemonic: "syscall",
            })
        );
        let svc_0 = 0xD400_0001u32.to_le_bytes();
        assert_eq!(
            audit_native_code_slice(NativeAuditArch::AArch64, &svc_0),
            Err(SiBridgeError::ProhibitedOpcodeDetected {
                arch: "aarch64",
                offset: 0,
                mnemonic: "SVC",
            })
        );
    }
}
