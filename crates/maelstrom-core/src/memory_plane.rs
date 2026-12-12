#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `memory_plane`: Soft-coded, strictly read-only Marionette memory-plane bindings schema and
//! bounded pointer-chain evaluator (`PROP-MEM-AUTO-01`, `W101_CLIENT_SIDE_EXCEPTION_20261110.md`).
//!
//! # Safety & Fail-Closed Invariants
//! 1. **Zero write capability:** Evaluates over [`crate::memory_reader::MemoryReader`] (`read_bytes`
//!    only). Memory writes, freezes, and patches are structurally impossible.
//! 2. **Pinned build SHA-256 gate:** Refuses `"auto"` or mismatched executable SHA-256 digests
//!    before issuing a single memory read.
//! 3. **Bounded pointer chains:** Caps bindings (`<= 256`), pointer hops (`1..=8`), string reads
//!    (`<= 256` bytes), canonical x64 user-space addresses (`0x1_0000..=0x0000_7FFF_FFFF_FFFF`),
//!    alignment, finite floats, scalar bounds, and optional torn-read equality fences.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry};
use crate::logical_contract::{AttachmentPlane, LogicalKey, LogicalValue, Observation};
use crate::memory_reader::MemoryReader;
use crate::mimicry::BindingStatus;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.memory.profile-bindings",
        inputs: &["memory-bindings-json", "module-regions", "memory-reader"],
        outputs: &["logical-observations"],
        subscribes: &[DataTopic::Context, DataTopic::Governance],
        publishes: &[DataTopic::Context],
    }],
    calls: &[
        "core.memory.read-contract",
        "core.contract.logical-blackboard",
    ],
};

/// Maximum number of logical bindings admitted in one [`MemoryPlaneProfile`].
pub const MAX_MEMORY_BINDINGS: usize = 256;

/// Maximum pointer-chain length (`offsets[0]` module RVA + up to 7 pointer displacements).
pub const MAX_POINTER_CHAIN_DEPTH: usize = 8;

/// Maximum UTF-8 string length decoded from a single memory binding (`256` bytes).
pub const MAX_MEMORY_STRING_BYTES: usize = 256;

/// Lowest valid x64 user-mode virtual address (`64 KiB` null/guard page floor).
pub const MIN_USER_VIRTUAL_ADDR: u64 = 0x0001_0000;

/// Highest canonical 48-bit x64 user-mode virtual address.
pub const MAX_USER_VIRTUAL_ADDR: u64 = 0x0000_7FFF_FFFF_FFFF;

/// Flexible JSON offset literal supporting signed/unsigned integers or `"0x..."` hex strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OffsetSpec {
    /// Unsigned integer byte offset.
    Unsigned(u64),
    /// Signed integer byte displacement.
    Signed(i64),
    /// Hexadecimal string literal (`"0x01A4B0"` or `"-0x10"`).
    Hex(String),
}

impl OffsetSpec {
    /// Parses this offset into a signed 64-bit displacement, failing closed on overflow or syntax error.
    pub fn to_i64(&self) -> Result<i64, String> {
        match self {
            Self::Unsigned(u) => i64::try_from(*u).map_err(|_| format!("offset {u} overflows i64")),
            Self::Signed(i) => Ok(*i),
            Self::Hex(s) => {
                let trimmed = s.trim();
                let (neg, rest) = match trimmed.strip_prefix('-') {
                    Some(r) => (true, r.trim()),
                    None => (false, trimmed),
                };
                let hex = rest
                    .strip_prefix("0x")
                    .or_else(|| rest.strip_prefix("0X"))
                    .ok_or_else(|| format!("hex offset '{s}' must start with 0x"))?;
                if hex.is_empty() || hex.len() > 16 {
                    return Err(format!("invalid hex offset '{s}'"));
                }
                let mag = u64::from_str_radix(hex, 16)
                    .map_err(|_| format!("invalid hex digits in offset '{s}'"))?;
                let signed =
                    i64::try_from(mag).map_err(|_| format!("hex offset '{s}' overflows i64"))?;
                Ok(if neg { -signed } else { signed })
            }
        }
    }

    /// Parses this offset as an unsigned 64-bit module RVA (`>= 0`).
    pub fn to_rva_u64(&self) -> Result<u64, String> {
        let v = self.to_i64()?;
        u64::try_from(v).map_err(|_| format!("module RVA offset {v} cannot be negative"))
    }
}

/// Scalar value type decoded at the terminal address of a pointer chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MemoryValueType {
    /// Strict 1-byte boolean (`0 => false`, `1 => true`, `2..=255 => Err`).
    BoolByte,
    /// Unsigned 8-bit integer.
    U8,
    /// Signed 8-bit integer.
    I8,
    /// Little-endian unsigned 16-bit integer.
    U16Le,
    /// Little-endian signed 16-bit integer.
    I16Le,
    /// Little-endian unsigned 32-bit integer.
    U32Le,
    /// Little-endian signed 32-bit integer.
    I32Le,
    /// Little-endian unsigned 64-bit integer (widened to `i64` if `<= i64::MAX`, else rejected).
    U64Le,
    /// Little-endian signed 64-bit integer.
    I64Le,
    /// Little-endian 32-bit IEEE-754 float (must be finite).
    F32Le,
    /// Little-endian 64-bit IEEE-754 float (must be finite).
    F64Le,
    /// Three contiguous little-endian `f32` coordinates (`12` bytes, all finite).
    Vec3F32Le,
    /// Fixed-width NUL-trimmed UTF-8 buffer (`1..=MAX_MEMORY_STRING_BYTES`).
    FixedUtf8 {
        /// Byte width to read before trimming trailing NUL bytes.
        byte_len: usize,
    },
    /// MSVC x64 Small-String-Optimized `std::string` (`24`-byte header: inline `< 16`, heap `>= 16`).
    MsvcUtf8String {
        /// Maximum string length accepted (`1..=MAX_MEMORY_STRING_BYTES`).
        max_bytes: usize,
    },
}

impl MemoryValueType {
    /// Terminal struct footprint read directly at `target_addr` (`24` for MSVC `std::string` header).
    pub fn root_footprint_bytes(&self) -> Result<usize, String> {
        match self {
            Self::BoolByte | Self::U8 | Self::I8 => Ok(1),
            Self::U16Le | Self::I16Le => Ok(2),
            Self::U32Le | Self::I32Le | Self::F32Le => Ok(4),
            Self::U64Le | Self::I64Le | Self::F64Le => Ok(8),
            Self::Vec3F32Le => Ok(12),
            Self::FixedUtf8 { byte_len } => {
                if *byte_len == 0 || *byte_len > MAX_MEMORY_STRING_BYTES {
                    return Err(format!(
                        "FixedUtf8 byte_len {byte_len} outside 1..={MAX_MEMORY_STRING_BYTES}"
                    ));
                }
                Ok(*byte_len)
            }
            Self::MsvcUtf8String { max_bytes } => {
                if *max_bytes == 0 || *max_bytes > MAX_MEMORY_STRING_BYTES {
                    return Err(format!(
                        "MsvcUtf8String max_bytes {max_bytes} outside 1..={MAX_MEMORY_STRING_BYTES}"
                    ));
                }
                Ok(24)
            }
        }
    }
}

/// Optional 32-bit struct-marker guard verified on the final dereferenced object pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryGuardSpec {
    /// Signed byte displacement from the final object base pointer.
    pub offset: i64,
    /// Expected little-endian `u32` type/magic marker.
    pub expected_u32_le: u32,
}

/// Optional inclusive plausibility range checked on numeric and `Vec3F32Le` readings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScalarBounds {
    /// Minimum finite inclusive value.
    pub min: f64,
    /// Maximum finite inclusive value.
    pub max: f64,
}

impl ScalarBounds {
    /// Validates `min` and `max` are finite and `min <= max`.
    pub fn validate(&self) -> Result<(), String> {
        if !self.min.is_finite() || !self.max.is_finite() || self.min > self.max {
            return Err("ScalarBounds requires finite min <= max".into());
        }
        Ok(())
    }

    fn check(&self, val: f64) -> Result<(), String> {
        if val < self.min || val > self.max {
            return Err(format!(
                "value {val} outside bounds [{}..={}]",
                self.min, self.max
            ));
        }
        Ok(())
    }
}

fn default_true() -> bool {
    true
}

/// Read-only wildcard AOB signature specification (`PROP-AOB-SIGNATURE-SCAN-01`) attached to a
/// [`MemoryBindingSpec`] to recover shifted RVAs after minor client patches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AobSignatureSpec {
    /// Space-separated hex bytes with `"??"` or `"?"` wildcards (e.g. `"48 8B 05 ?? ?? ?? ??"`).
    pub pattern: String,
    /// Optional byte offset from match start to a signed 32-bit RIP-relative displacement.
    #[serde(default)]
    pub rip_disp_offset: Option<usize>,
    /// Instruction byte length from match start used for RIP-relative target calculation.
    #[serde(default)]
    pub rip_insn_len: Option<usize>,
}

/// Outcome of scanning mapped module `.text` bytes for an [`AobSignatureSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AobRecoveryCandidate {
    /// Binding key being recovered.
    pub binding_key: LogicalKey,
    /// Recovered module RVA (always tagged `Candidate`, never auto-promoted to `Verified`).
    pub recovered_rva: u64,
    /// Qualification status (always [`BindingStatus::Candidate`]).
    pub status: BindingStatus,
}

impl AobSignatureSpec {
    /// Parses an IDA-style wildcard byte pattern into `Vec<Option<u8>>`, failing closed on empty
    /// or malformed tokens.
    pub fn parse_tokens(&self) -> Result<Vec<Option<u8>>, String> {
        let mut out = Vec::new();
        for tok in self.pattern.split_whitespace() {
            if tok == "?" || tok == "??" {
                out.push(None);
            } else if tok.len() == 2 && tok.bytes().all(|b| b.is_ascii_hexdigit()) {
                let b = u8::from_str_radix(tok, 16)
                    .map_err(|e| format!("invalid hex byte '{tok}': {e}"))?;
                out.push(Some(b));
            } else {
                return Err(format!("invalid AOB token '{tok}'"));
            }
        }
        if out.is_empty() || out.iter().all(Option::is_none) {
            return Err("AOB pattern must contain at least one non-wildcard byte".into());
        }
        if let (Some(off), Some(len)) = (self.rip_disp_offset, self.rip_insn_len) {
            if off.saturating_add(4) > len || len > out.len() {
                return Err("AOB rip_disp_offset/rip_insn_len out of pattern bounds".into());
            }
        }
        Ok(out)
    }

    /// Scans `module_bytes` (starting at RVA `section_rva_base`) strictly read-only.
    ///
    /// Fails closed on 0 matches or `>= 2` ambiguous matches, and resolves RIP-relative RVAs when
    /// `rip_disp_offset` and `rip_insn_len` are configured.
    pub fn scan_unique_rva(
        &self,
        section_rva_base: u64,
        module_bytes: &[u8],
    ) -> Result<u64, String> {
        let pat = self.parse_tokens()?;
        if module_bytes.len() < pat.len() {
            return Err("module_bytes shorter than AOB pattern".into());
        }
        let mut matches = Vec::new();
        for idx in 0..=module_bytes.len() - pat.len() {
            let window = &module_bytes[idx..idx + pat.len()];
            if pat
                .iter()
                .zip(window.iter())
                .all(|(p, &b)| p.is_none_or(|exact| exact == b))
            {
                matches.push(idx);
                if matches.len() > 1 {
                    return Err("ambiguous AOB signature: multiple matches found".into());
                }
            }
        }
        let Some(&hit_idx) = matches.first() else {
            return Err("AOB signature not found in module bytes".into());
        };
        let hit_rva = section_rva_base
            .checked_add(hit_idx as u64)
            .ok_or_else(|| "AOB hit_rva overflow".to_string())?;
        if let (Some(disp_off), Some(insn_len)) = (self.rip_disp_offset, self.rip_insn_len) {
            let disp_bytes: [u8; 4] = module_bytes[hit_idx + disp_off..hit_idx + disp_off + 4]
                .try_into()
                .map_err(|_| "short RIP displacement slice".to_string())?;
            let disp = i32::from_le_bytes(disp_bytes) as i64;
            let next_rip = (hit_rva as i64)
                .checked_add(insn_len as i64)
                .ok_or_else(|| "RIP overflow".to_string())?;
            let target = next_rip
                .checked_add(disp)
                .ok_or_else(|| "RIP target overflow".to_string())?;
            if target < 0 {
                return Err("negative RIP-relative target RVA".into());
            }
            Ok(target as u64)
        } else {
            Ok(hit_rva)
        }
    }
}

/// One read-only pointer-chain binding inside a [`MemoryPlaneProfile`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryBindingSpec {
    /// Loaded module basename (`"WizardGraphicalClient.exe"`).
    pub module: String,
    /// Non-empty offset chain (`offsets[0]` = unsigned module RVA; `offsets[1..]` = displacements).
    pub offsets: Vec<OffsetSpec>,
    /// Value decoder applied at the resolved terminal address.
    pub value_type: MemoryValueType,
    /// Qualification trust status (`Unbound`, `Candidate`, `Verified`, `RolledBack`).
    pub status: BindingStatus,
    /// Optional struct magic/vtable marker guard on the final object pointer.
    #[serde(default)]
    pub guard: Option<MemoryGuardSpec>,
    /// Optional finite numeric plausibility bounds.
    #[serde(default)]
    pub bounds: Option<ScalarBounds>,
    /// Re-reads the root slot and terminal bytes to reject mid-frame torn reads (`true` by default).
    #[serde(default = "default_true")]
    pub equality_fence: bool,
    /// Optional read-only AOB pattern for recovering shifted RVAs after a client patch.
    #[serde(default)]
    pub aob_signature: Option<AobSignatureSpec>,
}

impl MemoryBindingSpec {
    /// Validates module name, chain length (`1..=8`), RVA non-negativity, value size, and bounds.
    pub fn validate(&self) -> Result<(), String> {
        if self.module.trim().is_empty() {
            return Err("binding.module must not be empty".into());
        }
        if self.offsets.is_empty() || self.offsets.len() > MAX_POINTER_CHAIN_DEPTH {
            return Err(format!(
                "binding.offsets length {} outside 1..={MAX_POINTER_CHAIN_DEPTH}",
                self.offsets.len()
            ));
        }
        self.offsets[0].to_rva_u64()?;
        for step in &self.offsets[1..] {
            step.to_i64()?;
        }
        self.value_type.root_footprint_bytes()?;
        if let Some(ref b) = self.bounds {
            b.validate()?;
        }
        if let Some(ref aob) = self.aob_signature {
            aob.parse_tokens()?;
        }
        Ok(())
    }
}

/// Soft-coded JSON document (`games/<slug>/memory-bindings.json`) declaring read-only Marionette bindings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryPlaneProfile {
    /// Schema version (`1`).
    pub schema_version: u32,
    /// Game workspace identifier (`"w101"`).
    pub game_id: String,
    /// Pinned executable fingerprint (`<edition>-sha256:<64hex>` or `<64hex>`). Never `"auto"`.
    pub pinned_build_fingerprint: String,
    /// Target pointer width in bytes (`8` for 64-bit processes).
    pub pointer_width_bytes: u8,
    /// Map of validated [`LogicalKey`]s to read-only pointer-chain specifications.
    pub bindings: BTreeMap<LogicalKey, MemoryBindingSpec>,
    /// Record arrays (entity lists and the like), decoded by [`decode_collection_records`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub collections: BTreeMap<LogicalKey, MemoryCollectionSpec>,
}

impl MemoryPlaneProfile {
    /// Parses and validates a [`MemoryPlaneProfile`] from strict JSON text.
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let profile: Self =
            serde_json::from_str(raw).map_err(|e| format!("memory-bindings-json: {e}"))?;
        profile.validate()?;
        Ok(profile)
    }

    /// Extracts the 64-hex SHA-256 digest from `pinned_build_fingerprint`, failing closed on `"auto"`.
    pub fn expected_exe_sha256(&self) -> Result<&str, String> {
        let fp = self.pinned_build_fingerprint.trim();
        if fp.is_empty() || fp.eq_ignore_ascii_case("auto") {
            return Err("pinned_build_fingerprint cannot be empty or 'auto'".into());
        }
        let hex = match fp.rsplit_once("sha256:") {
            Some((_, h)) => h,
            None => fp,
        };
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "pinned_build_fingerprint '{fp}' must contain a full 64-hex SHA-256 digest"
            ));
        }
        Ok(hex)
    }

    /// Validates schema version, pointer width (`8`), build pin, and all binding definitions.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err(format!(
                "unsupported memory-bindings schema_version {} (expected 1)",
                self.schema_version
            ));
        }
        if self.game_id.trim().is_empty() {
            return Err("game_id must not be empty".into());
        }
        if self.pointer_width_bytes != 8 {
            return Err(format!(
                "unsupported pointer_width_bytes {} (expected 8 for x64)",
                self.pointer_width_bytes
            ));
        }
        self.expected_exe_sha256()?;
        if self.bindings.len() > MAX_MEMORY_BINDINGS {
            return Err(format!(
                "bindings count {} exceeds {MAX_MEMORY_BINDINGS}",
                self.bindings.len()
            ));
        }
        for (key, spec) in &self.bindings {
            spec.validate()
                .map_err(|e| format!("binding '{key}': {e}"))?;
        }
        if self.collections.len() > MAX_MEMORY_BINDINGS {
            return Err(format!(
                "collections count {} exceeds {MAX_MEMORY_BINDINGS}",
                self.collections.len()
            ));
        }
        for (key, spec) in &self.collections {
            spec.validate(&self.bindings)
                .map_err(|e| format!("collection '{key}': {e}"))?;
        }
        Ok(())
    }
}

/// Most records one collection may decode, bounding a read to `stride * 256` bytes. Live
/// entity lists in the shipped packs hold tens of entries.
pub const MAX_COLLECTION_RECORDS: usize = 256;

/// Largest record stride accepted (bytes). Records seen so far are a few hundred bytes
/// (Bedrock hitbox records: 0x98); 4 KiB rejects a mistyped stride before a huge read.
pub const MAX_COLLECTION_STRIDE: usize = 4096;

/// Most named fields per record.
pub const MAX_COLLECTION_FIELDS: usize = 16;

/// How the host finds a collection's first record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CollectionLocate {
    /// No static path: scan for values within `radius` (and `vertical` on y) of the anchor
    /// binding's `vec3` reading, then keep the longest run of at least `min_run` records that
    /// decode at the stride. Survives restarts, since no heap address is remembered.
    ContentNearAnchor {
        /// A `vec3_f32_le` binding in the same profile (usually the player pose).
        anchor: LogicalKey,
        /// Horizontal search radius, in the anchor's units.
        radius: f64,
        /// Vertical half-height of the search box.
        vertical: f64,
        /// Fewest consecutive valid records that count as the array.
        min_run: usize,
    },
}

/// One named field inside a record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionFieldSpec {
    /// Byte offset from the record start.
    pub offset: OffsetSpec,
    /// Numeric scalar or `vec3_f32_le`; strings are not allowed in records.
    pub value_type: MemoryValueType,
    /// Optional plausibility range; a record with a field outside it ends the run.
    #[serde(default)]
    pub bounds: Option<ScalarBounds>,
}

/// Axis-aligned box check: `max - min` must be positive on every axis and at most `max_size`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionExtentSpec {
    /// `vec3` field holding the low corner.
    pub min_field: String,
    /// `vec3` field holding the high corner.
    pub max_field: String,
    /// Largest plausible size on any axis.
    pub max_size: f64,
}

/// A read-only record array in a [`MemoryPlaneProfile`]: entity lists and the like.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryCollectionSpec {
    /// How to find the first record.
    pub locate: CollectionLocate,
    /// Bytes between consecutive records.
    pub stride: OffsetSpec,
    /// Upper bound on records read.
    pub max_records: usize,
    /// Named fields of each record.
    pub fields: BTreeMap<String, CollectionFieldSpec>,
    /// Optional bounding-box plausibility check.
    #[serde(default)]
    pub extent: Option<CollectionExtentSpec>,
    /// Qualification trust status.
    pub status: BindingStatus,
}

fn collection_field_width(t: &MemoryValueType) -> Option<usize> {
    match t {
        MemoryValueType::U8 | MemoryValueType::I8 => Some(1),
        MemoryValueType::U16Le | MemoryValueType::I16Le => Some(2),
        MemoryValueType::U32Le | MemoryValueType::I32Le | MemoryValueType::F32Le => Some(4),
        MemoryValueType::I64Le | MemoryValueType::F64Le => Some(8),
        MemoryValueType::Vec3F32Le => Some(12),
        _ => None,
    }
}

impl MemoryCollectionSpec {
    /// Record stride in bytes, validated.
    pub fn stride_bytes(&self) -> Result<usize, String> {
        let s = self.stride.to_i64()?;
        usize::try_from(s)
            .ok()
            .filter(|s| (1..=MAX_COLLECTION_STRIDE).contains(s))
            .ok_or_else(|| format!("stride {s} outside 1..={MAX_COLLECTION_STRIDE}"))
    }

    /// Checks bounds, that every field fits inside the stride, the extent's fields, and that
    /// the locate anchor is a `vec3` binding of the same profile.
    pub fn validate(
        &self,
        bindings: &BTreeMap<LogicalKey, MemoryBindingSpec>,
    ) -> Result<(), String> {
        let stride = self.stride_bytes()?;
        if self.max_records == 0 || self.max_records > MAX_COLLECTION_RECORDS {
            return Err(format!(
                "max_records {} outside 1..={MAX_COLLECTION_RECORDS}",
                self.max_records
            ));
        }
        if self.fields.is_empty() || self.fields.len() > MAX_COLLECTION_FIELDS {
            return Err(format!(
                "fields count {} outside 1..={MAX_COLLECTION_FIELDS}",
                self.fields.len()
            ));
        }
        for (name, f) in &self.fields {
            let width = collection_field_width(&f.value_type)
                .ok_or_else(|| format!("field '{name}': only numeric or vec3 values"))?;
            let off = usize::try_from(f.offset.to_i64()?)
                .map_err(|_| format!("field '{name}': negative offset"))?;
            if off + width > stride {
                return Err(format!("field '{name}' ends past the {stride}-byte stride"));
            }
            if let Some(b) = &f.bounds {
                b.validate()?;
            }
        }
        if let Some(e) = &self.extent {
            for f in [&e.min_field, &e.max_field] {
                match self.fields.get(f) {
                    Some(spec) if spec.value_type == MemoryValueType::Vec3F32Le => {}
                    _ => return Err(format!("extent field '{f}' must be a vec3 field")),
                }
            }
            if !(e.max_size.is_finite() && e.max_size > 0.0) {
                return Err("extent max_size must be finite and > 0".into());
            }
        }
        match &self.locate {
            CollectionLocate::ContentNearAnchor {
                anchor,
                radius,
                vertical,
                min_run,
            } => {
                match bindings.get(anchor) {
                    Some(b) if b.value_type == MemoryValueType::Vec3F32Le => {}
                    _ => return Err(format!("anchor '{anchor}' must be a vec3 binding")),
                }
                if !(radius.is_finite() && *radius > 0.0 && vertical.is_finite() && *vertical > 0.0)
                {
                    return Err("radius and vertical must be finite and > 0".into());
                }
                if *min_run == 0 || *min_run > self.max_records {
                    return Err(format!("min_run {min_run} outside 1..=max_records"));
                }
            }
        }
        Ok(())
    }
}

/// Decodes one field of a record at `at`, or `None` if it is out of the buffer, non-finite
/// or outside its bounds.
fn decode_collection_field(buf: &[u8], at: usize, f: &CollectionFieldSpec) -> Option<LogicalValue> {
    let off = at.checked_add(usize::try_from(f.offset.to_i64().ok()?).ok()?)?;
    let bytes = buf.get(off..off.checked_add(collection_field_width(&f.value_type)?)?)?;
    let f32_at = |i: usize| -> Option<f64> {
        let w: [u8; 4] = bytes.get(i..i + 4)?.try_into().ok()?;
        Some(f64::from(f32::from_le_bytes(w)))
    };
    let value = match f.value_type {
        MemoryValueType::U8 => LogicalValue::Int(i64::from(bytes[0])),
        MemoryValueType::I8 => LogicalValue::Int(i64::from(bytes[0] as i8)),
        MemoryValueType::U16Le => {
            LogicalValue::Int(i64::from(u16::from_le_bytes(bytes.try_into().ok()?)))
        }
        MemoryValueType::I16Le => {
            LogicalValue::Int(i64::from(i16::from_le_bytes(bytes.try_into().ok()?)))
        }
        MemoryValueType::U32Le => {
            LogicalValue::Int(i64::from(u32::from_le_bytes(bytes.try_into().ok()?)))
        }
        MemoryValueType::I32Le => {
            LogicalValue::Int(i64::from(i32::from_le_bytes(bytes.try_into().ok()?)))
        }
        MemoryValueType::I64Le => LogicalValue::Int(i64::from_le_bytes(bytes.try_into().ok()?)),
        MemoryValueType::F32Le => LogicalValue::Float(f32_at(0)?),
        MemoryValueType::F64Le => LogicalValue::Float(f64::from_le_bytes(bytes.try_into().ok()?)),
        MemoryValueType::Vec3F32Le => LogicalValue::Vec3([f32_at(0)?, f32_at(4)?, f32_at(8)?]),
        _ => return None,
    };
    let in_bounds =
        |v: f64| v.is_finite() && f.bounds.is_none_or(|b| (b.min..=b.max).contains(&v));
    let ok = match &value {
        LogicalValue::Int(i) => in_bounds(*i as f64),
        LogicalValue::Float(v) => in_bounds(*v),
        LogicalValue::Vec3(c) => c.iter().all(|v| in_bounds(*v)),
        _ => false,
    };
    ok.then_some(value)
}

/// Decodes consecutive records from `buf` (first record at offset 0), stopping at the first
/// record that fails a field or the extent check: that is the end of the live entries. Pure:
/// the host reads `buf`, so this never touches process memory.
pub fn decode_collection_records(
    spec: &MemoryCollectionSpec,
    buf: &[u8],
) -> Vec<BTreeMap<String, LogicalValue>> {
    let Ok(stride) = spec.stride_bytes() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut at = 0usize;
    while out.len() < spec.max_records && at + stride <= buf.len() {
        let mut rec = BTreeMap::new();
        for (name, f) in &spec.fields {
            match decode_collection_field(buf, at, f) {
                Some(v) => {
                    rec.insert(name.clone(), v);
                }
                None => return out,
            }
        }
        if let Some(e) = &spec.extent {
            let (Some(LogicalValue::Vec3(lo)), Some(LogicalValue::Vec3(hi))) =
                (rec.get(&e.min_field), rec.get(&e.max_field))
            else {
                return out;
            };
            if !(0..3).all(|i| {
                let size = hi[i] - lo[i];
                size > 0.0 && size <= e.max_size
            }) {
                return out;
            }
        }
        out.push(rec);
        at += stride;
    }
    out
}
/// Loaded module base address and mapped byte span supplied by the host probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleRegion {
    /// Virtual base address of the loaded module (`>= MIN_USER_VIRTUAL_ADDR`).
    pub base_addr: u64,
    /// Mapped byte span of the module (`> 0`).
    pub image_size: u64,
}

/// Runtime context required to evaluate a [`MemoryPlaneProfile`] against a [`MemoryReader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryEvaluationContext {
    /// Live or fixture 64-hex SHA-256 digest of the target executable.
    pub observed_image_sha256: String,
    /// Loaded module regions keyed by module basename.
    pub modules: BTreeMap<String, ModuleRegion>,
    /// When `true`, only [`BindingStatus::Verified`] bindings are evaluated (`Candidate` skipped/refused).
    pub require_verified_status: bool,
    /// Monotonic capture timestamp stamped onto emitted [`Observation`]s.
    pub timestamp_ns: u64,
    /// Host attach epoch generation stamped onto emitted [`Observation`]s.
    pub epoch_generation: u64,
}

/// Outcome report from evaluating all admissible bindings in a [`MemoryPlaneProfile`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryPlaneReadReport {
    /// Validated logical observations decoded from the reader.
    pub observations: Vec<Observation>,
    /// Per-key refusal reasons for bindings skipped or rejected fail-closed.
    pub refusals: BTreeMap<String, String>,
}

fn checked_user_addr(addr: u64) -> Result<u64, String> {
    if !(MIN_USER_VIRTUAL_ADDR..=MAX_USER_VIRTUAL_ADDR).contains(&addr) {
        return Err(format!("non-canonical-user-addr:0x{addr:X}"));
    }
    Ok(addr)
}

fn checked_aligned_ptr(ptr: u64) -> Result<u64, String> {
    checked_user_addr(ptr)?;
    if ptr % 8 != 0 {
        return Err(format!("misaligned-pointer:0x{ptr:X}"));
    }
    Ok(ptr)
}

fn add_signed_offset(base: u64, offset: i64) -> Result<u64, String> {
    if offset >= 0 {
        base.checked_add(offset as u64)
            .ok_or_else(|| "pointer-offset-overflow".into())
    } else {
        base.checked_sub(offset.unsigned_abs())
            .ok_or_else(|| "pointer-offset-underflow".into())
    }
}

fn read_u64_le<R: MemoryReader + ?Sized>(reader: &mut R, addr: u64) -> Result<u64, String> {
    let raw = reader.read_bytes(addr, 8)?;
    let arr: [u8; 8] = raw.try_into().map_err(|_| "short-u64-read".to_string())?;
    Ok(u64::from_le_bytes(arr))
}

/// Evaluates a single [`MemoryBindingSpec`] against `reader`, enforcing RVA bounds, pointer canonicality,
/// optional struct guards, value bounds, and optional torn-read equality fences.
pub fn evaluate_single_binding<R: MemoryReader + ?Sized>(
    spec: &MemoryBindingSpec,
    modules: &BTreeMap<String, ModuleRegion>,
    reader: &mut R,
    require_verified_status: bool,
) -> Result<LogicalValue, String> {
    spec.validate()?;
    match spec.status {
        BindingStatus::Verified => {}
        BindingStatus::Candidate if !require_verified_status => {}
        other => return Err(format!("binding-status-refused:{other:?}")),
    }

    let region = modules
        .get(&spec.module)
        .ok_or_else(|| format!("module-not-mapped:{}", spec.module))?;
    checked_user_addr(region.base_addr)?;
    if region.image_size == 0 {
        return Err("module-zero-image-size".into());
    }

    let rva = spec.offsets[0].to_rva_u64()?;
    let terminal_footprint = spec.value_type.root_footprint_bytes()? as u64;
    let first_read_len = if spec.offsets.len() == 1 {
        terminal_footprint
    } else {
        8
    };
    let rva_end = rva
        .checked_add(first_read_len)
        .ok_or_else(|| "rva-overflow".to_string())?;
    if rva_end > region.image_size {
        return Err(format!(
            "rva-out-of-module-bounds:0x{rva:X}+{first_read_len}>0x{:X}",
            region.image_size
        ));
    }

    let root_slot = region
        .base_addr
        .checked_add(rva)
        .ok_or_else(|| "module-base-overflow".to_string())?;
    checked_user_addr(root_slot)?;

    let (final_obj_ptr, target_addr, initial_root_ptr) = if spec.offsets.len() == 1 {
        (None, root_slot, None)
    } else {
        let root_ptr = checked_aligned_ptr(read_u64_le(reader, root_slot)?)?;
        let mut ptr = root_ptr;
        for step in &spec.offsets[1..spec.offsets.len() - 1] {
            let disp = step.to_i64()?;
            let next_slot = checked_user_addr(add_signed_offset(ptr, disp)?)?;
            ptr = checked_aligned_ptr(read_u64_le(reader, next_slot)?)?;
        }
        let last_disp = spec.offsets[spec.offsets.len() - 1].to_i64()?;
        let term = checked_user_addr(add_signed_offset(ptr, last_disp)?)?;
        (Some(ptr), term, Some(root_ptr))
    };

    if let Some(guard) = spec.guard {
        let obj_ptr = final_obj_ptr.unwrap_or(target_addr);
        let guard_addr = checked_user_addr(add_signed_offset(obj_ptr, guard.offset)?)?;
        let raw_guard = reader.read_bytes(guard_addr, 4)?;
        let actual = u32::from_le_bytes(
            raw_guard
                .try_into()
                .map_err(|_| "short-guard-read".to_string())?,
        );
        if actual != guard.expected_u32_le {
            return Err(format!(
                "guard-mismatch:0x{actual:08X}!=0x{:08X}",
                guard.expected_u32_le
            ));
        }
    }

    let raw_first = reader.read_bytes(target_addr, terminal_footprint as usize)?;
    let decoded =
        decode_terminal_bytes(&spec.value_type, spec.bounds.as_ref(), &raw_first, reader)?;

    if spec.equality_fence {
        if let Some(expected_root) = initial_root_ptr {
            let reread_root = read_u64_le(reader, root_slot)?;
            if reread_root != expected_root {
                return Err("torn-read:root-pointer-changed".into());
            }
        }
        let raw_second = reader.read_bytes(target_addr, terminal_footprint as usize)?;
        if raw_second != raw_first {
            return Err("torn-read:terminal-bytes-changed".into());
        }
    }

    Ok(decoded)
}

fn decode_terminal_bytes<R: MemoryReader + ?Sized>(
    value_type: &MemoryValueType,
    bounds: Option<&ScalarBounds>,
    raw: &[u8],
    reader: &mut R,
) -> Result<LogicalValue, String> {
    let check_num = |n: f64| -> Result<(), String> {
        if !n.is_finite() {
            return Err("non-finite-float".into());
        }
        if let Some(b) = bounds {
            b.check(n)?;
        }
        Ok(())
    };

    match value_type {
        MemoryValueType::BoolByte => match raw[0] {
            0 => Ok(LogicalValue::Bool(false)),
            1 => Ok(LogicalValue::Bool(true)),
            other => Err(format!("invalid-bool-byte:{other}")),
        },
        MemoryValueType::U8 => {
            let v = raw[0] as i64;
            check_num(v as f64)?;
            Ok(LogicalValue::Int(v))
        }
        MemoryValueType::I8 => {
            let v = (raw[0] as i8) as i64;
            check_num(v as f64)?;
            Ok(LogicalValue::Int(v))
        }
        MemoryValueType::U16Le => {
            let v = u16::from_le_bytes([raw[0], raw[1]]) as i64;
            check_num(v as f64)?;
            Ok(LogicalValue::Int(v))
        }
        MemoryValueType::I16Le => {
            let v = i16::from_le_bytes([raw[0], raw[1]]) as i64;
            check_num(v as f64)?;
            Ok(LogicalValue::Int(v))
        }
        MemoryValueType::U32Le => {
            let arr: [u8; 4] = raw.try_into().map_err(|_| "short-u32".to_string())?;
            let v = u32::from_le_bytes(arr) as i64;
            check_num(v as f64)?;
            Ok(LogicalValue::Int(v))
        }
        MemoryValueType::I32Le => {
            let arr: [u8; 4] = raw.try_into().map_err(|_| "short-i32".to_string())?;
            let v = i32::from_le_bytes(arr) as i64;
            check_num(v as f64)?;
            Ok(LogicalValue::Int(v))
        }
        MemoryValueType::U64Le => {
            let arr: [u8; 8] = raw.try_into().map_err(|_| "short-u64".to_string())?;
            let u = u64::from_le_bytes(arr);
            let v = i64::try_from(u).map_err(|_| format!("u64-overflows-i64:{u}"))?;
            check_num(v as f64)?;
            Ok(LogicalValue::Int(v))
        }
        MemoryValueType::I64Le => {
            let arr: [u8; 8] = raw.try_into().map_err(|_| "short-i64".to_string())?;
            let v = i64::from_le_bytes(arr);
            check_num(v as f64)?;
            Ok(LogicalValue::Int(v))
        }
        MemoryValueType::F32Le => {
            let arr: [u8; 4] = raw.try_into().map_err(|_| "short-f32".to_string())?;
            let v = f32::from_le_bytes(arr) as f64;
            check_num(v)?;
            Ok(LogicalValue::Float(v))
        }
        MemoryValueType::F64Le => {
            let arr: [u8; 8] = raw.try_into().map_err(|_| "short-f64".to_string())?;
            let v = f64::from_le_bytes(arr);
            check_num(v)?;
            Ok(LogicalValue::Float(v))
        }
        MemoryValueType::Vec3F32Le => {
            let x = f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as f64;
            let y = f32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as f64;
            let z = f32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as f64;
            check_num(x)?;
            check_num(y)?;
            check_num(z)?;
            Ok(LogicalValue::Vec3([x, y, z]))
        }
        MemoryValueType::FixedUtf8 { .. } => {
            let trimmed = match raw.iter().position(|&b| b == 0) {
                Some(end) => &raw[..end],
                None => raw,
            };
            let s = core::str::from_utf8(trimmed).map_err(|_| "invalid-utf8".to_string())?;
            Ok(LogicalValue::Text(s.to_string()))
        }
        MemoryValueType::MsvcUtf8String { max_bytes } => {
            // MSVC x64 `std::string` layout (24 bytes): `[buf_or_ptr: 16B, size: u64_le @ +16]`.
            let len_arr: [u8; 8] = raw[16..24]
                .try_into()
                .map_err(|_| "short-sso-header".to_string())?;
            let len = usize::try_from(u64::from_le_bytes(len_arr))
                .map_err(|_| "sso-length-overflow".to_string())?;
            let cap_limit = (*max_bytes).min(MAX_MEMORY_STRING_BYTES);
            if len > cap_limit {
                return Err(format!("sso-length-exceeds-max:{len}>{cap_limit}"));
            }
            if len < 16 {
                let s = core::str::from_utf8(&raw[..len])
                    .map_err(|_| "invalid-sso-utf8".to_string())?;
                Ok(LogicalValue::Text(s.to_string()))
            } else {
                let ptr_arr: [u8; 8] = raw[0..8]
                    .try_into()
                    .map_err(|_| "short-sso-ptr".to_string())?;
                let heap_ptr = checked_user_addr(u64::from_le_bytes(ptr_arr))?;
                let bytes = reader.read_bytes(heap_ptr, len)?;
                let s =
                    core::str::from_utf8(&bytes).map_err(|_| "invalid-heap-utf8".to_string())?;
                Ok(LogicalValue::Text(s.to_string()))
            }
        }
    }
}

/// Evaluates every binding in `profile` against `reader`, enforcing the profile's SHA-256 build pin first.
pub fn evaluate_memory_profile<R: MemoryReader + ?Sized>(
    profile: &MemoryPlaneProfile,
    ctx: &MemoryEvaluationContext,
    reader: &mut R,
) -> Result<MemoryPlaneReadReport, String> {
    profile.validate()?;
    if ctx.epoch_generation == 0 {
        return Err("epoch_generation must be >= 1".into());
    }
    let expected_sha = profile.expected_exe_sha256()?;
    if !expected_sha.eq_ignore_ascii_case(ctx.observed_image_sha256.trim()) {
        return Err(format!(
            "build-fingerprint-mismatch:expected={expected_sha},observed={}",
            ctx.observed_image_sha256
        ));
    }

    let mut observations = Vec::new();
    let mut refusals = BTreeMap::new();
    for (key, spec) in &profile.bindings {
        match evaluate_single_binding(spec, &ctx.modules, reader, ctx.require_verified_status) {
            Ok(value) => observations.push(Observation {
                key: key.clone(),
                value,
                timestamp_ns: ctx.timestamp_ns,
                plane: AttachmentPlane::Process,
                source: format!("marionette.mem:{}", spec.module),
                epoch_generation: ctx.epoch_generation,
            }),
            Err(why) => {
                refusals.insert(key.as_str().to_string(), why);
            }
        }
    }
    Ok(MemoryPlaneReadReport {
        observations,
        refusals,
    })
}

/// Borrowed invocation request for [`EvaluateMemoryBindings`].
pub struct MemoryBindingsRequest<'a> {
    /// Parsed soft-coded memory-plane profile.
    pub profile: &'a MemoryPlaneProfile,
    /// Verified target SHA-256, module bases, status gate, and epoch stamp.
    pub ctx: &'a MemoryEvaluationContext,
    /// Read-only memory snapshot (`SparseMockMemory` or cached process slice).
    pub snapshot_memory: &'a crate::memory_reader::SparseMockMemory,
}

/// Typed `MasterRegistry` capability contract for `"core.memory.profile-bindings"`.
pub struct EvaluateMemoryBindings;

impl Capability for EvaluateMemoryBindings {
    const ID: &'static str = "core.memory.profile-bindings";
    type Request<'a> = MemoryBindingsRequest<'a>;
    type Response = Result<MemoryPlaneReadReport, String>;
}

/// Stateless provider implementing [`EvaluateMemoryBindings`].
pub struct MemoryPlaneEvaluator;

impl CapabilityProvider<EvaluateMemoryBindings> for MemoryPlaneEvaluator {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(&self, req: MemoryBindingsRequest<'_>) -> Result<MemoryPlaneReadReport, String> {
        let mut mem = req.snapshot_memory.clone();
        evaluate_memory_profile(req.profile, req.ctx, &mut mem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory_reader::SparseMockMemory;

    const PIN_HASH: &str = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";

    #[test]
    fn profile_evaluates_pointer_chains_sso_strings_and_rejects_bad_pins_or_unmapped_reads() {
        let json = format!(
            r#"{{
              "schema_version": 1,
              "game_id": "w101",
              "pinned_build_fingerprint": "w101-sha256:{PIN_HASH}",
              "pointer_width_bytes": 8,
              "bindings": {{
                "world.player.pose": {{
                  "module": "WizardGraphicalClient.exe",
                  "offsets": ["0x1000", "0x20", "0x40"],
                  "value_type": {{ "kind": "vec3_f32_le" }},
                  "status": "Verified",
                  "guard": {{ "offset": 0, "expected_u32_le": 305419896 }},
                  "bounds": {{ "min": -50000.0, "max": 50000.0 }},
                  "equality_fence": true
                }},
                "world.zone.name": {{
                  "module": "WizardGraphicalClient.exe",
                  "offsets": ["0x1008", "0x10"],
                  "value_type": {{ "kind": "msvc_utf8_string", "max_bytes": 64 }},
                  "status": "Candidate"
                }}
              }}
            }}"#
        );
        let profile = MemoryPlaneProfile::from_json(&json).expect("valid profile");

        let mut mem = SparseMockMemory::default();
        let mod_base: u64 = 0x7FF6_0000_0000;
        let step1_obj: u64 = 0x0000_0200_1000;
        let actor_obj: u64 = 0x0000_0200_2000;
        mem.write_u64_le(mod_base + 0x1000, step1_obj);
        mem.write_u64_le(step1_obj + 0x20, actor_obj);
        mem.write_u32_le(actor_obj, 0x1234_5678); // 305419896 guard marker
        mem.write_f32_le(actor_obj + 0x40, 125.5);
        mem.write_f32_le(actor_obj + 0x44, -340.0);
        mem.write_f32_le(actor_obj + 0x48, 12.25);

        // Heap-allocated MSVC string (>= 16 bytes): "WizardCity/Commons" (18 bytes)
        let zone_holder: u64 = 0x0000_0200_3000;
        let heap_str: u64 = 0x0000_0200_4000;
        let text = b"WizardCity/Commons";
        mem.write_u64_le(mod_base + 0x1008, zone_holder);
        mem.write_u64_le(zone_holder + 0x10, heap_str);
        mem.write_u64_le(zone_holder + 0x18, 0);
        mem.write_u64_le(zone_holder + 0x20, text.len() as u64);
        mem.write_bytes(heap_str, text);

        let mut modules = BTreeMap::new();
        modules.insert(
            "WizardGraphicalClient.exe".into(),
            ModuleRegion {
                base_addr: mod_base,
                image_size: 0x0400_0000,
            },
        );

        // 1. Mismatched SHA-256 fails closed before reading.
        let bad_ctx = MemoryEvaluationContext {
            observed_image_sha256: "f".repeat(64),
            modules: modules.clone(),
            require_verified_status: false,
            timestamp_ns: 9_000,
            epoch_generation: 1,
        };
        assert!(evaluate_memory_profile(&profile, &bad_ctx, &mut mem).is_err());

        // 2. Diagnostic Observe (`require_verified_status: false`) decodes both Verified and Candidate.
        let diag_ctx = MemoryEvaluationContext {
            observed_image_sha256: PIN_HASH.into(),
            modules: modules.clone(),
            require_verified_status: false,
            timestamp_ns: 9_000,
            epoch_generation: 3,
        };
        let rep = evaluate_memory_profile(&profile, &diag_ctx, &mut mem).expect("eval");
        assert!(rep.refusals.is_empty(), "{:?}", rep.refusals);
        assert_eq!(rep.observations.len(), 2);

        // 3. Strict Verified mode (`require_verified_status: true`) refuses Candidate `world.zone.name`.
        let strict_ctx = MemoryEvaluationContext {
            require_verified_status: true,
            ..diag_ctx
        };
        let strict_rep = evaluate_memory_profile(&profile, &strict_ctx, &mut mem).expect("strict");
        assert_eq!(strict_rep.observations.len(), 1);
        assert_eq!(strict_rep.observations[0].key.as_str(), "world.player.pose");
        assert!(strict_rep.refusals.contains_key("world.zone.name"));
    }

    #[test]
    fn equality_fence_catches_mid_tick_torn_read_and_auto_pin_is_refused() {
        struct TornMockReader {
            reads: usize,
        }
        impl MemoryReader for TornMockReader {
            fn read_bytes(&mut self, _addr: u64, len: usize) -> Result<Vec<u8>, String> {
                self.reads += 1;
                // Mutate bytes on second read to simulate concurrent game thread write.
                Ok(alloc::vec![self.reads as u8; len])
            }
        }

        let spec = MemoryBindingSpec {
            module: "app.exe".into(),
            offsets: alloc::vec![OffsetSpec::Unsigned(0x100)],
            value_type: MemoryValueType::I32Le,
            status: BindingStatus::Verified,
            guard: None,
            bounds: None,
            equality_fence: true,
            aob_signature: None,
        };
        let mut modules = BTreeMap::new();
        modules.insert(
            "app.exe".into(),
            ModuleRegion {
                base_addr: 0x7FF6_0000_0000,
                image_size: 0x10_000,
            },
        );
        let mut reader = TornMockReader { reads: 0 };
        let err = evaluate_single_binding(&spec, &modules, &mut reader, true).unwrap_err();
        assert!(err.contains("torn-read"), "got: {err}");

        let auto_json = r#"{
          "schema_version": 1,
          "game_id": "w101",
          "pinned_build_fingerprint": "auto",
          "pointer_width_bytes": 8,
          "bindings": {}
        }"#;
        assert!(MemoryPlaneProfile::from_json(auto_json).is_err());
    }

    #[test]
    fn aob_signature_scanner_resolves_rip_relative_rva_and_rejects_ambiguous_hits() {
        let sig = AobSignatureSpec {
            pattern: "48 8B 05 ?? ?? ?? ?? 48 85 C0".into(),
            rip_disp_offset: Some(3),
            rip_insn_len: Some(7),
        };
        // Text section starts at RVA 0x1000; match is at offset 2 -> hit RVA 0x1002.
        // Next RIP = 0x1002 + 7 = 0x1009; disp = +0x0020_0000 -> target RVA = 0x0020_1009.
        let mut text = alloc::vec![0x90, 0x90, 0x48, 0x8B, 0x05];
        text.extend_from_slice(&0x0020_0000i32.to_le_bytes());
        text.extend_from_slice(&[0x48, 0x85, 0xC0, 0xC3]);

        let recovered = sig.scan_unique_rva(0x1000, &text).expect("unique hit");
        assert_eq!(recovered, 0x0020_1009);

        // Duplicate signature -> ambiguous fail-closed refusal.
        let mut dup = text.clone();
        dup.extend_from_slice(&text);
        let err = sig.scan_unique_rva(0x1000, &dup).unwrap_err();
        assert!(err.contains("ambiguous"), "got: {err}");
    }
}
