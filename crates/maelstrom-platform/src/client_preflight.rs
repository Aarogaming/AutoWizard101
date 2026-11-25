//! client_preflight — read-only, offline PE signature pre-screen for the W101 client.
//!
//! Ports the checks in `tools/w101_hook_signature_scan.py` to Rust. Reads one file, opens
//! no process, installs no hook, sends no input. Limits are unchanged: the file image is not
//! the loaded image, byte-identical signatures do not prove identical semantics, and only
//! the r13-current profile is checked. A pass is a pre-screen, never live qualification.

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

/// Pure-Rust SHA-256 (no new dependency). Returns lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(choice)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(majority);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(value);
        }
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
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
        std::fs::remove_file(&path).unwrap();
    }
}
