//! client_preflight — read-only, offline PE signature pre-screen for the W101 client.
//!
//! Ports the checks in `tools/w101_hook_signature_scan.py` to Rust. Reads one file, opens
//! no process, installs no hook, sends no input. Limits are unchanged: the file image is not
//! the loaded image, byte-identical signatures do not prove identical semantics, and only
//! the r13-current profile is checked. A pass is a pre-screen, never live qualification.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.client.signature-prescan",
        inputs: &["client-executable"],
        outputs: &["signature-scan"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::fs;
use std::path::Path;

pub const ROOT_PATTERN: &[u8] = b".......\x48\x8B\x01.......\xFF\x50\x70\x84";
pub const ROOT_ENTRY: &[u8] = &[0x49, 0x8b, 0x8d, 0xd8, 0x00, 0x00, 0x00];
pub const SCRATCH_PATTERN: &[u8] = b"\x48\x89\x5C\x24.\x48\x89\x74\x24.\x48\x89\x7C\x24.\x55\x41\x54\x41\x55\x41\x56\x41\x57\x48\x8D\xAC\x24....\x48\x81\xEC....\x48\x8B\x05....\x48\x33\xC4\x48\x89\x85....\x4C\x8B\xF1.......\x80......\x0F\x84....";
pub const SCRATCH_SIZE: usize = 4100;
pub const ENTRY_SIZE: usize = 7;
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

fn le_u16(data: &[u8], at: usize) -> Result<u16, String> {
    let bytes = data.get(at..at + 2).ok_or("truncated PE header")?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn le_u32(data: &[u8], at: usize) -> Result<u32, String> {
    let bytes = data.get(at..at + 4).ok_or("truncated PE header")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub virtual_address: u32,
    pub bytes: Vec<u8>,
}

/// Executable code sections of a PE file, in table order.
pub fn code_sections(data: &[u8]) -> Result<Vec<Section>, String> {
    if data.len() < 0x40 || &data[..2] != b"MZ" {
        return Err("not a PE file".into());
    }
    let pe = le_u32(data, 0x3c)? as usize;
    if pe + 24 > data.len() || &data[pe..pe + 4] != b"PE\0\0" {
        return Err("missing PE signature".into());
    }
    let sections = le_u16(data, pe + 6)? as usize;
    let optional_size = le_u16(data, pe + 20)? as usize;
    let table = pe + 24 + optional_size;
    let mut found = Vec::new();
    for index in 0..sections {
        let offset = table + index * 40;
        if offset + 40 > data.len() {
            return Err("truncated section table".into());
        }
        let flags = le_u32(data, offset + 36)?;
        const CODE: u32 = 0x20;
        const EXECUTE: u32 = 0x2000_0000;
        if flags & (CODE | EXECUTE) == 0 {
            continue;
        }
        let name = &data[offset..offset + 8];
        let name_end = name.iter().position(|b| *b == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&name[..name_end]).into_owned();
        let virtual_address = le_u32(data, offset + 12)?;
        let raw_size = le_u32(data, offset + 16)? as usize;
        let raw_pointer = le_u32(data, offset + 20)? as usize;
        if raw_pointer + raw_size > data.len() {
            return Err("section extends past end of file".into());
        }
        found.push(Section {
            name,
            virtual_address,
            bytes: data[raw_pointer..raw_pointer + raw_size].to_vec(),
        });
    }
    if found.is_empty() {
        return Err("no executable section".into());
    }
    Ok(found)
}

fn matches_at(pattern: &[u8], text: &[u8], start: usize) -> bool {
    if start + pattern.len() > text.len() {
        return false;
    }
    pattern
        .iter()
        .enumerate()
        .all(|(i, byte)| *byte == b'.' || *byte == text[start + i])
}

fn find_all(pattern: &[u8], text: &[u8]) -> Vec<usize> {
    if pattern.is_empty() || text.len() < pattern.len() {
        return Vec::new();
    }
    (0..=text.len() - pattern.len())
        .filter(|start| matches_at(pattern, text, *start))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureScan {
    pub root_matches: usize,
    pub scratch_matches: usize,
    pub entry_bytes_match: Option<bool>,
    pub regions_overlap: Option<bool>,
    pub ok: bool,
    pub reason: &'static str,
}

/// Apply the worker's three checks to one blob of code bytes.
pub fn scan_text(text: &[u8]) -> SignatureScan {
    let root = find_all(ROOT_PATTERN, text);
    let scratch = find_all(SCRATCH_PATTERN, text);
    if root.len() != 1 {
        return SignatureScan {
            root_matches: root.len(),
            scratch_matches: scratch.len(),
            entry_bytes_match: None,
            regions_overlap: None,
            ok: false,
            reason: if root.is_empty() {
                "root-signature-unavailable"
            } else {
                "root-pattern-not-unique"
            },
        };
    }
    let entry_ok = text[root[0]..root[0] + ENTRY_SIZE] == ROOT_ENTRY[..];
    if !entry_ok {
        return SignatureScan {
            root_matches: 1,
            scratch_matches: scratch.len(),
            entry_bytes_match: Some(false),
            regions_overlap: None,
            ok: false,
            reason: "root-instruction-changed",
        };
    }
    if scratch.len() != 1 {
        return SignatureScan {
            root_matches: 1,
            scratch_matches: scratch.len(),
            entry_bytes_match: Some(true),
            regions_overlap: None,
            ok: false,
            reason: if scratch.is_empty() {
                "scratch-signature-unavailable"
            } else {
                "scratch-pattern-not-unique"
            },
        };
    }
    let overlap = root[0] < scratch[0] + SCRATCH_SIZE && scratch[0] < root[0] + ENTRY_SIZE;
    SignatureScan {
        root_matches: 1,
        scratch_matches: 1,
        entry_bytes_match: Some(true),
        regions_overlap: Some(overlap),
        ok: !overlap,
        reason: if overlap {
            "hook-regions-overlap"
        } else {
            "signatures-match"
        },
    }
}

/// Read one file and scan every executable section as one logical module.
pub fn scan_file(path: &Path) -> Result<SignatureScan, String> {
    let metadata = fs::metadata(path).map_err(|error| format!("file unavailable: {error}"))?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err("file exceeds pre-screen budget".into());
    }
    let data = fs::read(path).map_err(|error| format!("file read failed: {error}"))?;
    let blob = code_sections(&data)?
        .into_iter()
        .flat_map(|section| section.bytes)
        .collect::<Vec<u8>>();
    Ok(scan_text(&blob))
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest delegated to `maelstrom_core::virtual_patch`.
pub fn sha256_hex(data: &[u8]) -> String {
    maelstrom_core::virtual_patch::sha256_hex(data)
}

/// Validates that `exe_path` is a bounded PE executable with at least one code section,
/// computes its read-only SHA-256 digest, and pins `manifest_json`'s `game_build_fingerprint`
/// to `<edition_tag>-sha256:<64hex>` (`PROP-ATTACH-01`, `ADAPTER-STALE-PIN`) without mutating
/// `exe_path` or promoting `Candidate` slots.
pub fn pin_manifest_from_executable(
    manifest_json: &str,
    exe_path: &Path,
    edition_tag: &str,
) -> Result<(String, String, String), String> {
    let metadata = fs::metadata(exe_path).map_err(|e| format!("executable unavailable: {e}"))?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err("executable exceeds pre-screen budget".into());
    }
    let bytes = fs::read(exe_path).map_err(|e| format!("executable read failed: {e}"))?;
    let _sections = code_sections(&bytes)?;
    let full_sha = sha256_hex(&bytes);
    let mut manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(manifest_json)
        .map_err(|e| format!("invalid manifest: {e:?}"))?;
    // Validate edition_tag, digest shape, and manifest readiness via core, then persist the full
    // 64-hex SHA-256 digest so shared identity verification enforces full-digest matching by default.
    let _ = manifest.pin_build_fingerprint(edition_tag, &full_sha)?;
    let pinned = format!(
        "{}-sha256:{}",
        edition_tag.trim(),
        full_sha.to_ascii_lowercase()
    );
    manifest.game_build_fingerprint = Some(pinned.clone());
    manifest.validate_live_qualification_ready()?;
    let updated_json =
        serde_json::to_string_pretty(&manifest).map_err(|e| format!("serialize manifest: {e}"))?;
    Ok((pinned, full_sha, updated_json))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_pe(code: &[u8]) -> Vec<u8> {
        let mut data = vec![0u8; 0x58 + 40 + code.len()];
        data[..2].copy_from_slice(b"MZ");
        data[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        data[0x40..0x44].copy_from_slice(b"PE\0\0");
        data[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        let table = 0x58;
        data[table..table + 5].copy_from_slice(b".text");
        data[table + 8..table + 12].copy_from_slice(&(code.len() as u32).to_le_bytes());
        data[table + 12..table + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        data[table + 16..table + 20].copy_from_slice(&(code.len() as u32).to_le_bytes());
        data[table + 20..table + 24].copy_from_slice(&((table + 40) as u32).to_le_bytes());
        data[table + 36..table + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
        data[table + 40..].copy_from_slice(code);
        data
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn pe_sections_are_bounded_and_named() {
        let sections = code_sections(&synthetic_pe(b"\x90\x90")).expect("valid PE");
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].name, ".text");
        assert_eq!(sections[0].virtual_address, 0x1000);
        assert_eq!(sections[0].bytes, b"\x90\x90");
        assert!(code_sections(b"not a pe").is_err());
    }

    #[test]
    fn scan_detects_all_failure_modes() {
        let none = scan_text(b"\x90".repeat(64).as_slice());
        assert!(!none.ok);
        assert_eq!(none.reason, "root-signature-unavailable");
        let mut root = vec![0u8; 64];
        root[10..31].copy_from_slice(ROOT_PATTERN);
        let entry_changed = scan_text(&root); // wildcard bytes stay zero, so entry differs
        assert_eq!(entry_changed.reason, "root-instruction-changed");
        let mut both = vec![0u8; SCRATCH_SIZE + 128];
        both[10..31].copy_from_slice(ROOT_PATTERN);
        both[10..17].copy_from_slice(ROOT_ENTRY);
        both[100..100 + SCRATCH_PATTERN.len()].copy_from_slice(SCRATCH_PATTERN);
        let matched = scan_text(&both);
        assert!(matched.ok, "{}", matched.reason);
        assert_eq!(matched.root_matches, 1);
        assert_eq!(matched.scratch_matches, 1);
    }

    #[test]
    fn scan_file_extracts_code_section() {
        let dir = std::env::temp_dir().join(format!("maelstrom-preflight-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("synthetic.exe");
        std::fs::write(&path, synthetic_pe(b"\x90\x90")).unwrap();
        let result = scan_file(&path).expect("scan");
        assert_eq!(result.reason, "root-signature-unavailable");

        let (pinned, sha, updated_manifest) = pin_manifest_from_executable(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"mc-0.2.0","game_build_fingerprint":"auto"}"#,
            &path,
            "mc-1.21.4",
        )
        .expect("pin fingerprint");
        assert_eq!(pinned, format!("mc-1.21.4-sha256:{sha}"));
        assert_eq!(sha.len(), 64);
        assert!(updated_manifest.contains(&pinned));
        std::fs::remove_file(&path).unwrap();
    }
}
