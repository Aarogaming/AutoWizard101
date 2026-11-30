//! `memory_decoders`: Pure-Rust, bounded, equality-fenced binary struct decoders
//! for Wizard101 client memory layouts (`ActorBody` pose, `ClientZone`, MSVC strings),
//! matching `tools/w101_pose_reader.py` and `tools/w101_zone_reader.py`.

use std::collections::BTreeMap;

pub const ACTOR_BODY_MARKER_PLAYER: u32 = 8;
pub const MAX_MSVC_STRING_BYTES: usize = 128;

/// Abstract read-only byte-slice transport (Win32 `ReadProcessMemory` or offline mock).
pub trait MemoryReader {
    fn read_bytes(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActorPoseReading {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub pitch: f32,
    pub roll: f32,
    pub yaw: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientZoneReading {
    pub zone_name: String,
}

fn validate_ptr(addr: u64, align: u64) -> Result<u64, String> {
    if addr < 0x10000 || (align > 1 && addr % align != 0) {
        return Err(format!("invalid-address:0x{addr:X}"));
    }
    Ok(addr)
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "short-read-u32".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| "short-read-u64".to_string())?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn read_f32_le(bytes: &[u8], offset: usize) -> Result<f32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "short-read-f32".to_string())?;
    Ok(f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Decodes an archived `ActorBody` pose at `body_addr` with equality fences to reject torn reads.
pub fn decode_actor_pose(
    reader: &mut impl MemoryReader,
    body_addr: u64,
) -> Result<ActorPoseReading, String> {
    let body = validate_ptr(body_addr, 8)?;
    let parent = reader.read_bytes(body + 72, 8)?;
    let _ = validate_ptr(read_u64_le(&parent, 0)?, 8)?;

    let marker = reader.read_bytes(body + 0x474, 4)?;
    if read_u32_le(&marker, 0)? != ACTOR_BODY_MARKER_PLAYER {
        return Err("actor-marker-mismatch".into());
    }

    let pose = reader.read_bytes(body + 88, 24)?;
    let x = read_f32_le(&pose, 0)?;
    let y = read_f32_le(&pose, 4)?;
    let z = read_f32_le(&pose, 8)?;
    let pitch = read_f32_le(&pose, 12)?;
    let roll = read_f32_le(&pose, 16)?;
    let yaw = read_f32_le(&pose, 20)?;

    if ![x, y, z, pitch, roll, yaw].iter().all(|v| v.is_finite()) {
        return Err("nonfinite-pose".into());
    }
    if x.abs().max(y.abs()).max(z.abs()) > 10_000_000.0
        || yaw.abs() > std::f32::consts::TAU + 0.01
    {
        return Err("implausible-pose".into());
    }

    // Equality fences reject torn identity or pose updates mid-read.
    if reader.read_bytes(body + 72, 8)? != parent {
        return Err("actor-identity-changed".into());
    }
    if reader.read_bytes(body + 0x474, 4)? != marker {
        return Err("actor-identity-changed".into());
    }
    if reader.read_bytes(body + 88, 24)? != pose {
        return Err("pose-changed-during-read".into());
    }

    Ok(ActorPoseReading {
        x,
        y,
        z,
        pitch,
        roll,
        yaw,
    })
}

/// Decodes an MSVC x64 `std::string` (24-byte SSO header at `header_addr`).
pub fn decode_msvc_string(
    reader: &mut impl MemoryReader,
    header_addr: u64,
    max_len: usize,
) -> Result<(String, Vec<u8>, Vec<u8>, u64), String> {
    let header = reader.read_bytes(header_addr, 24)?;
    let len = read_u64_le(&header, 16)? as usize;
    if len == 0 || len > max_len {
        return Err("invalid-string-length".into());
    }
    let str_addr = if len >= 16 {
        validate_ptr(read_u64_le(&header, 0)?, 1)?
    } else {
        header_addr
    };
    let raw = reader.read_bytes(str_addr, len)?;
    let text = String::from_utf8(raw.clone()).map_err(|_| "invalid-utf8-string".to_string())?;
    Ok((text, header, raw, str_addr))
}

fn is_valid_zone_path(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    if !(2..=16).contains(&parts.len()) {
        return false;
    }
    parts.iter().all(|seg| {
        !seg.is_empty()
            && seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// Decodes `ClientObject +304 -> ClientZone +88` (`std::string`) with equality fences.
pub fn decode_client_zone(
    reader: &mut impl MemoryReader,
    client_obj_addr: u64,
) -> Result<ClientZoneReading, String> {
    let owner = validate_ptr(client_obj_addr, 8)?;
    let owner_vtable = reader.read_bytes(owner, 8)?;
    let _ = validate_ptr(read_u64_le(&owner_vtable, 0)?, 8)?;

    let zone_raw = reader.read_bytes(owner + 304, 8)?;
    let zone = validate_ptr(read_u64_le(&zone_raw, 0)?, 8)?;

    let (name, header, raw, str_addr) =
        decode_msvc_string(reader, zone + 88, MAX_MSVC_STRING_BYTES)?;
    if !is_valid_zone_path(&name) {
        return Err("invalid-zone-path".into());
    }

    if reader.read_bytes(str_addr, raw.len())? != raw {
        return Err("zone-string-changed".into());
    }
    if reader.read_bytes(zone + 88, 24)? != header {
        return Err("zone-header-changed".into());
    }
    if reader.read_bytes(owner + 304, 8)? != zone_raw {
        return Err("zone-binding-changed".into());
    }

    Ok(ClientZoneReading { zone_name: name })
}

/// In-memory sparse mock `MemoryReader` for offline unit tests and replay fixtures.
#[derive(Debug, Default)]
pub struct SparseMockMemory {
    pages: BTreeMap<u64, u8>,
}

impl SparseMockMemory {
    pub fn write_bytes(&mut self, addr: u64, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            self.pages.insert(addr + i as u64, b);
        }
    }

    pub fn write_u32_le(&mut self, addr: u64, val: u32) {
        self.write_bytes(addr, &val.to_le_bytes());
    }

    pub fn write_u64_le(&mut self, addr: u64, val: u64) {
        self.write_bytes(addr, &val.to_le_bytes());
    }

    pub fn write_f32_le(&mut self, addr: u64, val: f32) {
        self.write_bytes(addr, &val.to_le_bytes());
    }
}

impl MemoryReader for SparseMockMemory {
    fn read_bytes(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let b = self
                .pages
                .get(&(addr + i as u64))
                .copied()
                .ok_or_else(|| format!("unmapped-read:0x{:X}", addr + i as u64))?;
            out.push(b);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_actor_pose_and_rejects_bad_marker() {
        let mut mem = SparseMockMemory::default();
        let body = 0x2000_0000u64;
        mem.write_u64_le(body + 72, 0x3000_0000);
        mem.write_u32_le(body + 0x474, 8);
        mem.write_f32_le(body + 88, 125.5);
        mem.write_f32_le(body + 92, -42.0);
        mem.write_f32_le(body + 96, 10.25);
        mem.write_f32_le(body + 100, 0.0);
        mem.write_f32_le(body + 104, 0.0);
        mem.write_f32_le(body + 108, 1.5);

        let pose = decode_actor_pose(&mut mem, body).expect("pose");
        assert!((pose.x - 125.5).abs() < 1e-4);
        assert!((pose.y - (-42.0)).abs() < 1e-4);
        assert!((pose.yaw - 1.5).abs() < 1e-4);

        mem.write_u32_le(body + 0x474, 9);
        assert_eq!(
            decode_actor_pose(&mut mem, body).unwrap_err(),
            "actor-marker-mismatch"
        );
    }

    #[test]
    fn decodes_client_zone_inline_and_heap_msvc_strings() {
        let mut mem = SparseMockMemory::default();
        let client = 0x4000_0000u64;
        let zone = 0x5000_0000u64;
        let heap_str = 0x6000_0000u64;
        mem.write_u64_le(client, 0x7FF0_0000_0000);
        mem.write_u64_le(client + 304, zone);

        // Heap-allocated zone path (>= 16 bytes)
        let path = b"WizardCity/WC_Hub";
        mem.write_bytes(heap_str, path);
        mem.write_bytes(zone + 88, &[0u8; 24]);
        mem.write_u64_le(zone + 88, heap_str);
        mem.write_u64_le(zone + 88 + 16, path.len() as u64);

        let decoded = decode_client_zone(&mut mem, client).expect("heap zone");
        assert_eq!(decoded.zone_name, "WizardCity/WC_Hub");

        // Inline SSO zone path (< 16 bytes)
        let short_path = b"WC/Commons";
        mem.write_bytes(zone + 88, &[0u8; 24]);
        mem.write_bytes(zone + 88, short_path);
        mem.write_u64_le(zone + 88 + 16, short_path.len() as u64);
        let decoded_short = decode_client_zone(&mut mem, client).expect("inline zone");
        assert_eq!(decoded_short.zone_name, "WC/Commons");
    }
}
