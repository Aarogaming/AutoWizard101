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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuelPhase {
    Starting,
    PrePlanning,
    Planning,
    PreExecution,
    Execution,
    Resolution,
    Victory,
    Ended,
}

impl DuelPhase {
    pub fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Starting),
            1 => Some(Self::PrePlanning),
            2 => Some(Self::Planning),
            3 => Some(Self::PreExecution),
            4 => Some(Self::Execution),
            5 => Some(Self::Resolution),
            6 => Some(Self::Victory),
            7 => Some(Self::Ended),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuelStateReading {
    pub duel_id: u64,
    pub round_number: i32,
    pub phase: DuelPhase,
    pub participant_owner_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientRegistryIdentity {
    pub owner_addr: u64,
    pub character_id: u64,
    pub stats_addr: u64,
    pub nodes_visited: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovingPoseLimits {
    pub max_planar_speed: f32,
    pub max_vertical_speed: f32,
    pub max_angular_speed: f32,
}

/// Validates that the kinematic delta between two `ActorPoseReading` samples
/// over `dt_seconds` does not exceed calibrated planar, vertical, or angular limits.
pub fn validate_moving_pose_delta(
    prev: &ActorPoseReading,
    next: &ActorPoseReading,
    dt_seconds: f32,
    limits: MovingPoseLimits,
) -> Result<(), String> {
    if !dt_seconds.is_finite() || dt_seconds <= 0.0 {
        return Err("invalid-dt-seconds".into());
    }
    let dx = next.x - prev.x;
    let dy = next.y - prev.y;
    let dz = next.z - prev.z;
    let planar_speed = (dx * dx + dy * dy).sqrt() / dt_seconds;
    let vertical_speed = dz.abs() / dt_seconds;
    let mut dyaw = (next.yaw - prev.yaw).abs();
    if dyaw > std::f32::consts::PI {
        dyaw = std::f32::consts::TAU - dyaw;
    }
    let angular_speed = dyaw / dt_seconds;

    if planar_speed > limits.max_planar_speed {
        return Err(format!("planar-speed-exceeded:{planar_speed:.2}"));
    }
    if vertical_speed > limits.max_vertical_speed {
        return Err(format!("vertical-speed-exceeded:{vertical_speed:.2}"));
    }
    if angular_speed > limits.max_angular_speed {
        return Err(format!("angular-speed-exceeded:{angular_speed:.2}"));
    }
    Ok(())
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

fn read_i32_le(bytes: &[u8], offset: usize) -> Result<i32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "short-read-i32".to_string())?;
    Ok(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Decodes an archived `Duel` object (`duel + 72` identity/participants, `duel + 192` round/phase)
/// with equality fences to reject torn updates.
pub fn decode_duel_struct(
    reader: &mut impl MemoryReader,
    duel_addr: u64,
    expected_duel_id: Option<u64>,
) -> Result<DuelStateReading, String> {
    let duel = validate_ptr(duel_addr, 8)?;
    let identity = reader.read_bytes(duel + 72, 24)?;
    let duel_id = read_u64_le(&identity, 0)?;
    let start = read_u64_le(&identity, 8)?;
    let end = read_u64_le(&identity, 16)?;

    if duel_id == 0 || expected_duel_id.is_some_and(|exp| exp != duel_id) {
        return Err("duel-id-mismatch".into());
    }

    let vector = if start == 0 && end == 0 {
        Vec::new()
    } else {
        let _ = validate_ptr(start, 8)?;
        let _ = validate_ptr(end, 8)?;
        if end < start {
            return Err("participant-vector-bounds".into());
        }
        let size = (end - start) as usize;
        if size % 16 != 0 || size > 8 * 16 {
            return Err("participant-vector-size".into());
        }
        if size == 0 {
            Vec::new()
        } else {
            reader.read_bytes(start, size)?
        }
    };

    let mut owners = Vec::new();
    for chunk in vector.chunks_exact(16) {
        let participant = validate_ptr(read_u64_le(chunk, 0)?, 8)?;
        let owner_bytes = reader.read_bytes(participant + 112, 8)?;
        let owner = read_u64_le(&owner_bytes, 0)?;
        if owner == 0 || owners.contains(&owner) {
            return Err("duplicate-or-zero-owner".into());
        }
        owners.push(owner);
    }

    let turn = reader.read_bytes(duel + 192, 8)?;
    let round_number = read_i32_le(&turn, 0)?;
    let phase_code = read_i32_le(&turn, 4)?;
    let phase = DuelPhase::from_code(phase_code).ok_or_else(|| "duel-phase-invalid".to_string())?;
    if !(0..=10_000).contains(&round_number) {
        return Err("duel-round-invalid".into());
    }

    // Equality fences reject torn state mid-read.
    if reader.read_bytes(duel + 72, 24)? != identity {
        return Err("changed-duel-context".into());
    }
    if reader.read_bytes(duel + 192, 8)? != turn {
        return Err("changed-duel-context".into());
    }

    owners.sort_unstable();
    Ok(DuelStateReading {
        duel_id,
        round_number,
        phase,
        participant_owner_ids: owners,
    })
}

/// Decodes a hash-bucket registry entry (`w101_identity.py`) for `key` with cycle/node
/// bounds (`<= 16`), refcount validation (`control + 8 > 0`), and `0x1C0`/`0x230` offsets.
pub fn decode_client_registry_identity(
    reader: &mut impl MemoryReader,
    sentinel: u64,
    buckets: u64,
    mask: u64,
    key: u64,
) -> Result<ClientRegistryIdentity, String> {
    if key == 0 {
        return Err("local-key-unavailable".into());
    }
    if mask > 0xFFFFF || (mask & (mask + 1)) != 0 {
        return Err("invalid-bucket-mask".into());
    }
    let sentinel = validate_ptr(sentinel, 8)?;
    let buckets = validate_ptr(buckets, 8)?;
    let index = ((key >> 32) ^ (key & 0xFFFF_FFFF)) & mask;
    let pair_raw = reader.read_bytes(buckets + index * 16, 16)?;
    let first = validate_ptr(read_u64_le(&pair_raw, 0)?, 8)?;
    let last = validate_ptr(read_u64_le(&pair_raw, 8)?, 8)?;
    if first == sentinel {
        return Err("local-object-not-found".into());
    }
    let end = validate_ptr(read_u64_le(&reader.read_bytes(last, 8)?, 0)?, 8)?;

    let mut visited = Vec::new();
    let mut node = first;
    let mut matched_owner = None;
    let mut matched_control = None;
    while node != end {
        if visited.contains(&node) {
            return Err("registry-cycle".into());
        }
        if visited.len() >= 16 {
            return Err("node-budget".into());
        }
        let raw = reader.read_bytes(node, 40)?;
        visited.push(node);
        let next_node = read_u64_le(&raw, 0)?;
        let node_key = read_u64_le(&raw, 16)?;
        let owner = read_u64_le(&raw, 24)?;
        let control = read_u64_le(&raw, 32)?;
        if node_key == key {
            matched_owner = Some(validate_ptr(owner, 8)?);
            matched_control = Some(validate_ptr(control, 8)?);
            break;
        }
        if node_key > key {
            return Err("local-object-not-found".into());
        }
        node = validate_ptr(next_node, 8)?;
    }

    let owner_addr = matched_owner.ok_or_else(|| "local-object-not-found".to_string())?;
    let control_addr = matched_control.ok_or_else(|| "local-object-not-found".to_string())?;
    if read_i32_le(&reader.read_bytes(control_addr + 8, 4)?, 0)? <= 0 {
        return Err("owner-expired".into());
    }
    let character_id = read_u64_le(&reader.read_bytes(owner_addr + 0x1C0, 8)?, 0)?;
    let stats_addr = validate_ptr(read_u64_le(&reader.read_bytes(owner_addr + 0x230, 8)?, 0)?, 8)?;
    Ok(ClientRegistryIdentity {
        owner_addr,
        character_id,
        stats_addr,
        nodes_visited: visited.len(),
    })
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

    #[test]
    fn decodes_duel_struct_and_participants() {
        let mut mem = SparseMockMemory::default();
        let duel = 0x7000_0000u64;
        let vec_start = 0x7100_0000u64;
        let p1 = 0x7200_0000u64;
        let p2 = 0x7200_1000u64;

        mem.write_u64_le(duel + 72, 999);
        mem.write_u64_le(duel + 80, vec_start);
        mem.write_u64_le(duel + 88, vec_start + 32);
        mem.write_u64_le(vec_start, p1);
        mem.write_u64_le(vec_start + 8, 0);
        mem.write_u64_le(vec_start + 16, p2);
        mem.write_u64_le(vec_start + 24, 0);

        mem.write_u64_le(p1 + 112, 101);
        mem.write_u64_le(p2 + 112, 202);
        mem.write_bytes(duel + 192, &3i32.to_le_bytes());
        mem.write_bytes(duel + 196, &2i32.to_le_bytes()); // Planning

        let parsed = decode_duel_struct(&mut mem, duel, Some(999)).expect("duel");
        assert_eq!(parsed.duel_id, 999);
        assert_eq!(parsed.round_number, 3);
        assert_eq!(parsed.phase, DuelPhase::Planning);
        assert_eq!(parsed.participant_owner_ids, vec![101, 202]);
    }

    #[test]
    fn decodes_client_registry_identity_bucket_and_rejects_expired_owner() {
        let mut mem = SparseMockMemory::default();
        let sentinel = 0x8000_0000u64;
        let buckets = 0x8100_0000u64;
        let mask = 0xFFu64;
        let key = 0x0000_0001_0000_0005u64; // (1 ^ 5) & 0xFF = 4
        let node = 0x8200_0000u64;
        let last = 0x8200_1000u64;
        let end = 0x8200_2000u64;
        let owner = 0x8300_0000u64;
        let control = 0x8400_0000u64;
        let stats = 0x8500_0000u64;

        mem.write_u64_le(buckets + 4 * 16, node);
        mem.write_u64_le(buckets + 4 * 16 + 8, last);
        mem.write_u64_le(last, end);

        mem.write_u64_le(node, end);
        mem.write_u64_le(node + 8, 0);
        mem.write_u64_le(node + 16, key);
        mem.write_u64_le(node + 24, owner);
        mem.write_u64_le(node + 32, control);

        mem.write_bytes(control + 8, &1i32.to_le_bytes());
        mem.write_u64_le(owner + 0x1C0, 77777);
        mem.write_u64_le(owner + 0x230, stats);

        let id = decode_client_registry_identity(&mut mem, sentinel, buckets, mask, key)
            .expect("identity");
        assert_eq!(id.owner_addr, owner);
        assert_eq!(id.character_id, 77777);
        assert_eq!(id.stats_addr, stats);
        assert_eq!(id.nodes_visited, 1);

        mem.write_bytes(control + 8, &0i32.to_le_bytes());
        assert_eq!(
            decode_client_registry_identity(&mut mem, sentinel, buckets, mask, key).unwrap_err(),
            "owner-expired"
        );
    }

    #[test]
    fn validates_moving_pose_kinematic_deltas_and_rejects_teleport_spikes() {
        let p0 = ActorPoseReading {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            pitch: 0.0,
            roll: 0.0,
            yaw: 0.1,
        };
        let p1 = ActorPoseReading {
            x: 20.0,
            y: 0.0,
            z: 0.5,
            pitch: 0.0,
            roll: 0.0,
            yaw: 0.2,
        };
        let limits = MovingPoseLimits {
            max_planar_speed: 600.0,
            max_vertical_speed: 200.0,
            max_angular_speed: 8.0,
        };
        assert!(validate_moving_pose_delta(&p0, &p1, 0.05, limits).is_ok());

        let spike = ActorPoseReading {
            x: 5000.0,
            ..p1
        };
        assert!(validate_moving_pose_delta(&p0, &spike, 0.05, limits).is_err());
    }
}
