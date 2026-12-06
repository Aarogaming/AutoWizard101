#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `bedrock_build`: Pure-Rust, read-only Minecraft Bedrock (`Minecraft.Windows.exe` +
//! `AppxManifest.xml`) build identity & drift inspector (`minecraft.client.build-drift`).
//!
//! # Purpose & Safety Invariants
//! - Closes the `minecraft/build-drift` Marionette gap (`docs/MARIONETTE_BACKEND_20261206.md`)
//!   without Win32 FFI or external XML/PE crates.
//! - Strictly read-only over explicit directories/bytes: rejects symlinks, `..` traversal,
//!   oversize manifests (`> 1 MiB`), oversize executables (`> 512 MiB`), missing/duplicate
//!   `<Identity>` tags, and invalid PE headers fail-closed.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path};

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry,
};
use maelstrom_core::logical_contract::{AttachmentPlane, LogicalKey, LogicalValue, Observation};
use serde::{Deserialize, Serialize};

use crate::client_preflight::{code_sections, sha256_hex};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "minecraft.client.build-drift",
        inputs: &["install-root", "expected-fingerprint"],
        outputs: &["bedrock-build-report"],
        subscribes: &[DataTopic::Governance],
        publishes: &[DataTopic::Context],
    }],
    calls: &["core.contract.logical-blackboard"],
};

/// Maximum `AppxManifest.xml` file size accepted (`1 MiB`).
pub const MAX_APPX_MANIFEST_BYTES: u64 = 1_048_576;

/// Maximum `Minecraft.Windows.exe` file size accepted (`512 MiB`).
pub const MAX_BEDROCK_EXE_BYTES: u64 = 512 * 1_048_576;

/// Maximum vanilla pack `manifest.json` size accepted (`256 KiB`).
pub const MAX_VANILLA_PACK_MANIFEST_BYTES: u64 = 256 * 1024;

/// `VS_FIXEDFILEINFO.dwSignature` magic constant in Win32 `RT_VERSION` resources.
const VS_FFI_SIGNATURE: u32 = 0xFEEF_04BD;

/// `VS_FIXEDFILEINFO.dwStrucVersion` (`1.0`).
const VS_FFI_STRUC_VERSION: u32 = 0x0001_0000;

/// Win32 `RT_VERSION` resource type ID (`16`).
const RT_VERSION_ID: u32 = 16;

/// Maximum entries scanned per `IMAGE_RESOURCE_DIRECTORY` level.
const MAX_RESOURCE_ENTRIES_PER_LEVEL: usize = 64;

/// Parsed `<Identity>` metadata from a Bedrock MSIX/GDK `AppxManifest.xml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppxIdentity {
    /// Package family stem (`"Microsoft.MinecraftUWP"` or `"Microsoft.MinecraftWindowsBeta"`).
    pub name: String,
    /// Four-part package version `[major, minor, build, revision]`.
    pub version: [u16; 4],
    /// Optional processor architecture (`"x64"`).
    pub processor_architecture: Option<String>,
    /// Optional publisher DN string.
    pub publisher: Option<String>,
    /// Lowercase 64-hex SHA-256 digest of the raw `AppxManifest.xml` bytes.
    pub manifest_sha256: String,
}

/// Drift severity between an inspected Bedrock install and a pinned baseline fingerprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BedrockDriftTier {
    /// Executable SHA-256 matches the pinned baseline fingerprint exactly.
    Tier0PinnedMatch,
    /// No baseline pin supplied yet (`"auto"` / initial discovery); read-only pin candidate emitted.
    UnpinnedBaselineCandidate,
    /// Executable SHA-256 changed, but PE64 + `AppxIdentity.name` and `(major, minor)` match.
    Tier1MinorRevisionDrift,
    /// Executable SHA-256 changed and `(major, minor)` version advanced or changed.
    Tier2FeatureVersionDrift,
    /// Corrupt PE, missing executable code section, or unexpected `AppxIdentity.name`.
    Tier3StructuralMismatch,
}

/// Complete offline inspection and drift report for a Bedrock installation directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BedrockBuildDriftReport {
    /// Parsed `AppxManifest.xml` `<Identity>` record.
    pub appx: AppxIdentity,
    /// Lowercase 64-hex SHA-256 digest of `Minecraft.Windows.exe`.
    pub exe_sha256: String,
    /// Size of `Minecraft.Windows.exe` in bytes.
    pub exe_size_bytes: u64,
    /// Number of executable code sections found in `Minecraft.Windows.exe`.
    pub code_section_count: usize,
    /// Optional 4-part `VS_FIXEDFILEINFO` file version extracted from `.rsrc`.
    pub pe_file_version: Option<[u16; 4]>,
    /// Optional SHA-256 of `data/resource_packs/vanilla/manifest.json` if present.
    pub vanilla_resource_manifest_sha256: Option<String>,
    /// Canonical full-SHA-256 pin string (`bedrock-<ver>-sha256:<64hex>`).
    pub candidate_build_fingerprint: String,
    /// Drift classification against `expected_fingerprint`.
    pub drift_tier: BedrockDriftTier,
}

impl BedrockBuildDriftReport {
    /// Projects this build inspection into `Process`-plane [`Observation`]s for [`maelstrom_core::logical_contract::LogicalBlackboard`].
    pub fn to_logical_observations(
        &self,
        epoch_generation: u64,
        timestamp_ns: u64,
    ) -> Result<Vec<Observation>, String> {
        if epoch_generation == 0 {
            return Err("epoch_generation must be >= 1".into());
        }
        let ver = format!(
            "{}.{}.{}.{}",
            self.appx.version[0], self.appx.version[1], self.appx.version[2], self.appx.version[3]
        );
        Ok(vec![
            Observation {
                key: LogicalKey::new("build.bedrock.version")?,
                value: LogicalValue::Text(ver),
                timestamp_ns,
                plane: AttachmentPlane::Process,
                source: "minecraft.client.build-drift".into(),
                epoch_generation,
            },
            Observation {
                key: LogicalKey::new("build.bedrock.exe_sha256")?,
                value: LogicalValue::Text(self.exe_sha256.clone()),
                timestamp_ns,
                plane: AttachmentPlane::Process,
                source: "minecraft.client.build-drift".into(),
                epoch_generation,
            },
        ])
    }
}

fn parse_four_part_version(raw: &str) -> Result<[u16; 4], String> {
    let parts: Vec<&str> = raw.trim().split('.').collect();
    if parts.len() != 4 {
        return Err(format!(
            "expected 4-part version 'major.minor.build.rev', got '{raw}'"
        ));
    }
    let mut out = [0u16; 4];
    for (i, part) in parts.iter().enumerate() {
        out[i] = part
            .parse::<u16>()
            .map_err(|_| format!("invalid u16 component '{part}' in version '{raw}'"))?;
    }
    Ok(out)
}

fn extract_xml_attr(attrs: &str, attr_name: &str) -> Result<Option<String>, String> {
    let mut rest = attrs;
    while !rest.is_empty() {
        let trimmed = rest.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('/') {
            break;
        }
        let Some(eq_idx) = trimmed.find('=') else {
            return Err("malformed XML attribute without '='".into());
        };
        let key = trimmed[..eq_idx].trim();
        let after_eq = trimmed[eq_idx + 1..].trim_start();
        let quote = after_eq
            .chars()
            .next()
            .ok_or_else(|| format!("missing quote for attribute '{key}'"))?;
        if quote != '"' && quote != '\'' {
            return Err(format!("unquoted XML attribute '{key}'"));
        }
        let val_start = &after_eq[quote.len_utf8()..];
        let Some(end_idx) = val_start.find(quote) else {
            return Err(format!("unterminated quote for XML attribute '{key}'"));
        };
        let value = &val_start[..end_idx];
        if key == attr_name {
            return Ok(Some(value.to_string()));
        }
        rest = &val_start[end_idx + quote.len_utf8()..];
    }
    Ok(None)
}

/// Parses `<Identity ...>` from `AppxManifest.xml` bytes, failing closed on `0` or `>1` `<Identity>` elements.
pub fn parse_appx_identity_bytes(raw: &[u8]) -> Result<AppxIdentity, String> {
    if raw.len() as u64 > MAX_APPX_MANIFEST_BYTES {
        return Err(format!(
            "AppxManifest.xml exceeds {MAX_APPX_MANIFEST_BYTES} bytes"
        ));
    }
    let manifest_sha256 = sha256_hex(raw);
    let stripped = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    let xml = std::str::from_utf8(stripped).map_err(|e| format!("AppxManifest UTF-8: {e}"))?;

    let mut cursor = 0usize;
    let bytes = xml.as_bytes();
    let mut found_attrs: Option<&str> = None;

    while cursor < bytes.len() {
        let Some(rel_lt) = xml[cursor..].find('<') else {
            break;
        };
        let lt = cursor + rel_lt;
        let tail = &xml[lt..];
        if tail.starts_with("<!--") {
            let Some(end_c) = tail.find("-->") else {
                return Err("unterminated XML comment in AppxManifest.xml".into());
            };
            cursor = lt + end_c + 3;
            continue;
        }
        if tail.starts_with("<?") {
            let Some(end_pi) = tail.find("?>") else {
                return Err("unterminated XML processing instruction".into());
            };
            cursor = lt + end_pi + 2;
            continue;
        }
        let Some(rel_gt) = tail.find('>') else {
            return Err("unterminated '<' tag in AppxManifest.xml".into());
        };
        let inside = &tail[1..rel_gt];
        let tag_trimmed = inside.trim_start();
        if let Some(after_ident) = tag_trimmed.strip_prefix("Identity") {
            if after_ident.is_empty()
                || after_ident.starts_with(char::is_whitespace)
                || after_ident.starts_with('/')
            {
                if found_attrs.is_some() {
                    return Err("duplicate <Identity> element in AppxManifest.xml".into());
                }
                found_attrs = Some(after_ident);
            }
        }
        cursor = lt + rel_gt + 1;
    }

    let attrs =
        found_attrs.ok_or_else(|| "missing <Identity> element in AppxManifest.xml".to_string())?;
    let name = extract_xml_attr(attrs, "Name")?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "missing non-empty Identity Name attribute".to_string())?;
    let ver_str = extract_xml_attr(attrs, "Version")?
        .ok_or_else(|| "missing Identity Version attribute".to_string())?;
    let version = parse_four_part_version(&ver_str)?;
    let processor_architecture = extract_xml_attr(attrs, "ProcessorArchitecture")?;
    let publisher = extract_xml_attr(attrs, "Publisher")?;

    Ok(AppxIdentity {
        name,
        version,
        processor_architecture,
        publisher,
        manifest_sha256,
    })
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let s = buf.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let s = buf.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Extracts the optional 4-part `VS_FIXEDFILEINFO` file version from a PE32/PE32+ binary's `.rsrc` tree.
pub fn parse_pe_file_version(pe: &[u8]) -> Result<Option<[u16; 4]>, String> {
    if read_u16_le(pe, 0) != Some(0x5A4D) {
        return Err("missing MZ header".into());
    }
    let pe_off = read_u32_le(pe, 0x3C).ok_or("truncated DOS header")? as usize;
    if pe.get(pe_off..pe_off.saturating_add(4)) != Some(b"PE\0\0") {
        return Err("missing PE\\0\\0 signature".into());
    }
    let coff = pe_off + 4;
    let num_sections = read_u16_le(pe, coff + 2).ok_or("truncated COFF header")? as usize;
    let opt_size = read_u16_le(pe, coff + 16).ok_or("truncated COFF optional size")? as usize;
    let opt = coff + 20;
    let magic = read_u16_le(pe, opt).ok_or("missing OptionalHeader magic")?;
    let rsrc_dir_entry_off = match magic {
        0x020B => opt + 112 + 2 * 8, // PE32+ DataDirectory[2] (Resource)
        0x010B => opt + 96 + 2 * 8,  // PE32 DataDirectory[2] (Resource)
        _ => return Err(format!("unsupported PE OptionalHeader magic 0x{magic:04X}")),
    };
    if rsrc_dir_entry_off + 8 > opt + opt_size {
        return Ok(None);
    }
    let rsrc_rva = read_u32_le(pe, rsrc_dir_entry_off).ok_or("truncated resource directory")?;
    let rsrc_size = read_u32_le(pe, rsrc_dir_entry_off + 4).ok_or("truncated resource size")?;
    if rsrc_rva == 0 || rsrc_size == 0 {
        return Ok(None);
    }

    let sec_base = opt + opt_size;
    let map_rva = |rva: u32, len: usize| -> Option<&[u8]> {
        for idx in 0..num_sections.min(96) {
            let sh = sec_base + idx * 40;
            let va = read_u32_le(pe, sh + 12)?;
            let vsize = read_u32_le(pe, sh + 8)?;
            let raw_size = read_u32_le(pe, sh + 16)?;
            let raw_ptr = read_u32_le(pe, sh + 20)?;
            let span = vsize.max(raw_size);
            if rva >= va && rva < va.saturating_add(span) {
                let delta = (rva - va) as usize;
                let file_off = (raw_ptr as usize).checked_add(delta)?;
                let file_end = file_off.checked_add(len)?;
                if delta.checked_add(len)? <= raw_size as usize {
                    return pe.get(file_off..file_end);
                }
            }
        }
        None
    };

    let rsrc_blob = map_rva(rsrc_rva, rsrc_size as usize).ok_or("unmapped .rsrc section")?;

    let find_dir_entry = |dir_off: usize, want_id: Option<u32>| -> Option<(bool, usize)> {
        let named = read_u16_le(rsrc_blob, dir_off.checked_add(12)?)? as usize;
        let id_cnt = read_u16_le(rsrc_blob, dir_off.checked_add(14)?)? as usize;
        let total = named
            .checked_add(id_cnt)?
            .min(MAX_RESOURCE_ENTRIES_PER_LEVEL);
        for i in 0..total {
            let e_off = dir_off.checked_add(16)?.checked_add(i * 8)?;
            let name_or_id = read_u32_le(rsrc_blob, e_off)?;
            let target = read_u32_le(rsrc_blob, e_off + 4)?;
            let matches = match want_id {
                Some(id) => (name_or_id & 0x8000_0000) == 0 && name_or_id == id,
                None => true,
            };
            if matches {
                let is_subdir = (target & 0x8000_0000) != 0;
                let child_off = (target & 0x7FFF_FFFF) as usize;
                return Some((is_subdir, child_off));
            }
        }
        None
    };

    let Some((true, lvl2)) = find_dir_entry(0, Some(RT_VERSION_ID)) else {
        return Ok(None);
    };
    let Some((true, lvl3)) = find_dir_entry(lvl2, None) else {
        return Ok(None);
    };
    let Some((false, data_entry_off)) = find_dir_entry(lvl3, None) else {
        return Ok(None);
    };
    let ver_rva = read_u32_le(rsrc_blob, data_entry_off).ok_or("truncated resource data entry")?;
    let ver_len =
        read_u32_le(rsrc_blob, data_entry_off + 4).ok_or("truncated resource data len")? as usize;
    if ver_len < 52 || ver_len > 65_536 {
        return Err("invalid RT_VERSION payload size".into());
    }
    let ver_bytes = map_rva(ver_rva, ver_len).ok_or("unmapped RT_VERSION payload")?;

    let mut pos = 0usize;
    while pos + 52 <= ver_bytes.len() {
        if read_u32_le(ver_bytes, pos) == Some(VS_FFI_SIGNATURE)
            && read_u32_le(ver_bytes, pos + 4) == Some(VS_FFI_STRUC_VERSION)
        {
            let ms = read_u32_le(ver_bytes, pos + 8).ok_or("short VS_FIXEDFILEINFO")?;
            let ls = read_u32_le(ver_bytes, pos + 12).ok_or("short VS_FIXEDFILEINFO")?;
            return Ok(Some([
                (ms >> 16) as u16,
                (ms & 0xFFFF) as u16,
                (ls >> 16) as u16,
                (ls & 0xFFFF) as u16,
            ]));
        }
        pos += 4;
    }
    Ok(None)
}

fn read_bounded_non_symlink(root: &Path, rel: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    if Path::new(rel)
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!("disallowed relative path '{rel}'"));
    }
    let full = root.join(rel);
    let meta =
        fs::symlink_metadata(&full).map_err(|e| format!("stat '{}': {e}", full.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("refusing non-regular file '{}'", full.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "'{}' size {} exceeds cap {max_bytes}",
            full.display(),
            meta.len()
        ));
    }
    let mut buf = Vec::new();
    File::open(&full)
        .map_err(|e| format!("open '{}': {e}", full.display()))?
        .take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read '{}': {e}", full.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("'{}' grew past cap {max_bytes}", full.display()));
    }
    Ok(buf)
}

fn parse_expected_pin(fp: &str) -> Result<Option<(Option<(u16, u16)>, String)>, String> {
    let trimmed = fp.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    let (edition_opt, hex) = match trimmed.rsplit_once("-sha256:") {
        Some((ed, h)) => (Some(ed), h),
        None => (None, trimmed),
    };
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "expected_fingerprint '{trimmed}' must carry a 64-hex SHA-256 digest"
        ));
    }
    let parsed_maj_min = edition_opt.and_then(|ed| {
        let ver_part = ed.strip_prefix("bedrock-").unwrap_or(ed);
        let mut nums = ver_part.split('.').filter_map(|p| p.parse::<u16>().ok());
        Some((nums.next()?, nums.next()?))
    });
    Ok(Some((parsed_maj_min, hex.to_ascii_lowercase())))
}

/// Inspects a Bedrock installation folder (`AppxManifest.xml` + `Minecraft.Windows.exe`) read-only.
pub fn inspect_bedrock_install(
    install_root: &Path,
    expected_fingerprint: Option<&str>,
) -> Result<BedrockBuildDriftReport, String> {
    let root_meta = fs::symlink_metadata(install_root)
        .map_err(|e| format!("stat install_root '{}': {e}", install_root.display()))?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err("install_root must be a non-symlink directory".into());
    }

    let appx_bytes =
        read_bounded_non_symlink(install_root, "AppxManifest.xml", MAX_APPX_MANIFEST_BYTES)?;
    let appx = parse_appx_identity_bytes(&appx_bytes)?;

    let exe_bytes =
        read_bounded_non_symlink(install_root, "Minecraft.Windows.exe", MAX_BEDROCK_EXE_BYTES)?;
    let exe_size_bytes = exe_bytes.len() as u64;
    let exe_sha256 = sha256_hex(&exe_bytes);

    let sections = match code_sections(&exe_bytes) {
        Ok(s) => s,
        Err(_) => Vec::new(),
    };
    let pe_file_version = parse_pe_file_version(&exe_bytes).ok().flatten();

    let vanilla_rel = "data/resource_packs/vanilla/manifest.json";
    let vanilla_resource_manifest_sha256 = if install_root.join(vanilla_rel).exists() {
        let v_bytes =
            read_bounded_non_symlink(install_root, vanilla_rel, MAX_VANILLA_PACK_MANIFEST_BYTES)?;
        let _: serde_json::Value =
            serde_json::from_slice(&v_bytes).map_err(|e| format!("vanilla manifest JSON: {e}"))?;
        Some(sha256_hex(&v_bytes))
    } else {
        None
    };

    let ver_for_edition = pe_file_version.unwrap_or(appx.version);
    let edition = format!(
        "bedrock-{}.{}.{}.{}",
        ver_for_edition[0], ver_for_edition[1], ver_for_edition[2], ver_for_edition[3]
    );
    let mut temp_manifest = AdapterManifest::from_json(
        r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.1.0","archetype":"3d-action"}"#,
    )
    .map_err(|e| format!("skeleton manifest: {e:?}"))?;
    temp_manifest
        .pin_build_fingerprint(&edition, &exe_sha256)
        .map_err(|e| format!("pin_build_fingerprint: {e:?}"))?;
    let candidate_build_fingerprint = temp_manifest
        .game_build_fingerprint
        .ok_or_else(|| "missing pinned fingerprint".to_string())?;

    let valid_minecraft_pkg = appx.name.starts_with("Microsoft.Minecraft");
    let drift_tier = if sections.is_empty() || !valid_minecraft_pkg {
        BedrockDriftTier::Tier3StructuralMismatch
    } else {
        match expected_fingerprint {
            None => BedrockDriftTier::UnpinnedBaselineCandidate,
            Some(fp) => match parse_expected_pin(fp)? {
                None => BedrockDriftTier::UnpinnedBaselineCandidate,
                Some((_, ref expected_sha)) if expected_sha == &exe_sha256 => {
                    BedrockDriftTier::Tier0PinnedMatch
                }
                Some((Some((exp_maj, exp_min)), _))
                    if (ver_for_edition[0], ver_for_edition[1]) != (exp_maj, exp_min) =>
                {
                    BedrockDriftTier::Tier2FeatureVersionDrift
                }
                Some(_) => BedrockDriftTier::Tier1MinorRevisionDrift,
            },
        }
    };

    Ok(BedrockBuildDriftReport {
        appx,
        exe_sha256,
        exe_size_bytes,
        code_section_count: sections.len(),
        pe_file_version,
        vanilla_resource_manifest_sha256,
        candidate_build_fingerprint,
        drift_tier,
    })
}

/// Borrowed invocation request for [`InspectBedrockBuildDrift`].
pub struct BedrockBuildDriftRequest<'a> {
    /// Bedrock installation root directory.
    pub install_root: &'a Path,
    /// Optional pinned fingerprint from `games/minecraft/manifest.json`.
    pub expected_fingerprint: Option<&'a str>,
}

/// Typed `MasterRegistry` capability contract for `"minecraft.client.build-drift"`.
pub struct InspectBedrockBuildDrift;

impl Capability for InspectBedrockBuildDrift {
    const ID: &'static str = "minecraft.client.build-drift";
    type Request<'a> = BedrockBuildDriftRequest<'a>;
    type Response = Result<BedrockBuildDriftReport, String>;
}

/// Stateless provider implementing [`InspectBedrockBuildDrift`].
pub struct BedrockBuildInspector;

impl CapabilityProvider<InspectBedrockBuildDrift> for BedrockBuildInspector {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(&self, req: BedrockBuildDriftRequest<'_>) -> Result<BedrockBuildDriftReport, String> {
        inspect_bedrock_install(req.install_root, req.expected_fingerprint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a minimal valid PE32+ image with one `.text` code section for deterministic offline tests.
    fn synthetic_pe64(code_byte: u8) -> Vec<u8> {
        let mut pe = vec![0u8; 0x400];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        // COFF: Machine=AMD64 (0x8664), NumberOfSections=1, SizeOfOptionalHeader=0xF0
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        pe[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
        pe[0x94..0x96].copy_from_slice(&0x00F0u16.to_le_bytes());
        // OptionalHeader PE32+ magic 0x020B
        let opt = 0x98;
        pe[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes());
        // Section header `.text` at opt + 0xF0 = 0x188
        let sh = opt + 0xF0;
        pe[sh..sh + 5].copy_from_slice(b".text");
        pe[sh + 8..sh + 12].copy_from_slice(&0x100u32.to_le_bytes()); // VirtualSize
        pe[sh + 12..sh + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // VirtualAddress
        pe[sh + 16..sh + 20].copy_from_slice(&0x100u32.to_le_bytes()); // SizeOfRawData
        pe[sh + 20..sh + 24].copy_from_slice(&0x200u32.to_le_bytes()); // PointerToRawData
        pe[sh + 36..sh + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes()); // IMAGE_SCN_CNT_CODE | EXECUTE | READ
        for b in &mut pe[0x200..0x300] {
            *b = code_byte;
        }
        pe
    }

    #[test]
    fn bedrock_build_inspector_classifies_match_minor_major_and_structural_drift() {
        let dir = tempfile::tempdir().expect("tempdir");
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <!-- MSIX manifest -->
        <Package>
          <Identity Name="Microsoft.MinecraftUWP" Publisher="CN=Microsoft" Version="1.26.6501.0" ProcessorArchitecture="x64" />
        </Package>"#;
        fs::write(dir.path().join("AppxManifest.xml"), xml).unwrap();
        let pe_v1 = synthetic_pe64(0x90);
        let sha_v1 = sha256_hex(&pe_v1);
        fs::write(dir.path().join("Minecraft.Windows.exe"), &pe_v1).unwrap();

        // 1. `"auto"` -> UnpinnedBaselineCandidate with full 64-hex SHA-256 pin
        let cand = inspect_bedrock_install(dir.path(), Some("auto")).unwrap();
        assert_eq!(cand.drift_tier, BedrockDriftTier::UnpinnedBaselineCandidate);
        assert!(cand.candidate_build_fingerprint.ends_with(&sha_v1));
        assert_eq!(cand.to_logical_observations(1, 100).unwrap().len(), 2);

        // 2. Exact pin match -> Tier0PinnedMatch
        let exact =
            inspect_bedrock_install(dir.path(), Some(&cand.candidate_build_fingerprint)).unwrap();
        assert_eq!(exact.drift_tier, BedrockDriftTier::Tier0PinnedMatch);

        // 3. Hotfix binary change under same 1.26 -> Tier1MinorRevisionDrift
        let pe_v2 = synthetic_pe64(0xCC);
        fs::write(dir.path().join("Minecraft.Windows.exe"), &pe_v2).unwrap();
        let minor =
            inspect_bedrock_install(dir.path(), Some(&cand.candidate_build_fingerprint)).unwrap();
        assert_eq!(minor.drift_tier, BedrockDriftTier::Tier1MinorRevisionDrift);

        // 4. Feature update 1.27 -> Tier2FeatureVersionDrift
        let xml_127 = xml.replace("1.26.6501.0", "1.27.0.0");
        fs::write(dir.path().join("AppxManifest.xml"), xml_127).unwrap();
        let major =
            inspect_bedrock_install(dir.path(), Some(&cand.candidate_build_fingerprint)).unwrap();
        assert_eq!(major.drift_tier, BedrockDriftTier::Tier2FeatureVersionDrift);

        // 5. Duplicate `<Identity>` fails closed
        let dup_xml = r#"<Package><Identity Name="Microsoft.MinecraftUWP" Version="1.0.0.0"/><Identity Name="Microsoft.MinecraftUWP" Version="1.0.0.0"/></Package>"#;
        assert!(parse_appx_identity_bytes(dup_xml.as_bytes()).is_err());
    }
}
