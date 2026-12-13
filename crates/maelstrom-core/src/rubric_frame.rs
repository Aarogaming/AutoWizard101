#![forbid(unsafe_code)]
//! `rubric_frame`: Fixed-shape, zero-allocation dimensional tick digest (`PROP-UI-STATE-01` /
//! `PROP-SCORE-01`). Combines an 8×8 edge-gradient pHash, a 256-bit spatial occupancy bit-grid
//! (`[u64; 4]`), normalized `[0.0, 1.0]` Q16 meter slots, pose confidence, modal flags, and an
//! explicit `unknown_mask` so unknown sensors remain first-class without heap allocation.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.vision.tick-digest",
        inputs: &["bgra-frame", "meters"],
        outputs: &["rubric-frame", "distance"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::state_hash::compute_edge_grid_phash;
use serde::{Deserialize, Serialize};

/// Number of fixed-point meter channels stored per tick frame.
pub const RUBRIC_METER_SLOTS: usize = 8;

/// Bit in [`TickRubricFrame::unknown_mask`] set when `pose_confidence` is missing/non-finite.
pub const POSE_UNKNOWN_BIT: u32 = 1 << RUBRIC_METER_SLOTS;

/// Fixed-shape dimensional state frame computed in the hot tick loop without heap allocation.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TickRubricFrame {
    pub schema_version: u32,
    pub modal_flags: u32,
    /// Bit `0..=7`: meter slot `i` was `Unknown`; bit `8`: `pose_confidence` was `Unknown`.
    pub unknown_mask: u32,
    pub pose_confidence_q16: u16,
    /// Fixed number of `u64` words in `rubric_bits` (`4` -> 256 spatial bits).
    pub rubric_words: u16,
    pub tick_seq: u64,
    pub sim_time_ms: f64,
    pub edge_phash: u64,
    /// 16×16 spatial luma-occupancy signature packed LSB-first (`[u64; 4]`).
    pub rubric_bits: [u64; 4],
    /// Normalized `[0.0, 1.0]` meter readings scaled to `0..=65535`.
    pub meter_ratios_q16: [u16; RUBRIC_METER_SLOTS],
}

impl TickRubricFrame {
    pub const SCHEMA_VERSION: u32 = 1;

    /// hot_path
    ///
    /// Encodes an optional normalized `[0.0, 1.0]` ratio into `(u16_q16, is_unknown)`.
    #[inline]
    pub fn encode_q16(value: Option<f64>) -> (u16, bool) {
        match value {
            Some(v) if v.is_finite() => {
                let clamped = v.clamp(0.0, 1.0);
                // Threshold rationale: scale [0.0, 1.0] to full unsigned 16-bit integer range (65535.0).
                ((clamped * 65535.0 + 0.5) as u16, false)
            }
            _ => (0, true),
        }
    }

    /// hot_path
    ///
    /// Decodes a Q16 meter integer back into normalized `[0.0, 1.0]`.
    #[inline]
    pub fn decode_q16(q: u16) -> f64 {
        (q as f64) / 65535.0
    }

    /// hot_path
    ///
    /// Builds a `TickRubricFrame` directly from a BGRA8 buffer and fixed sensor arrays using
    /// stack-only integer math (`0` heap allocations).
    #[allow(clippy::too_many_arguments)]
    pub fn from_bgra(
        tick_seq: u64,
        sim_time_ms: f64,
        modal_flags: u32,
        bgra: &[u8],
        width: usize,
        height: usize,
        meters: [Option<f64>; RUBRIC_METER_SLOTS],
        pose_confidence: Option<f64>,
    ) -> Self {
        let edge_phash = compute_edge_grid_phash(bgra, width, height);
        let mut rubric_bits = [0u64; 4];

        if width >= 16
            && height >= 16
            && bgra.len() >= width.saturating_mul(height).saturating_mul(4)
        {
            let mut luma_cells = [0u32; 256];
            let mut sum = 0u32;
            let mut gy = 0usize;
            while gy < 16 {
                let y = (gy * (height - 1)) / 15;
                let row_base = y * width * 4;
                let mut gx = 0usize;
                while gx < 16 {
                    let x = (gx * (width - 1)) / 15;
                    let idx = row_base + x * 4;
                    let b = bgra[idx] as u32;
                    let g = bgra[idx + 1] as u32;
                    let r = bgra[idx + 2] as u32;
                    // Rec.601 integer luma approximation: (77*R + 150*G + 29*B) / 256.
                    let luma = (r * 77 + g * 150 + b * 29) >> 8;
                    luma_cells[gy * 16 + gx] = luma;
                    sum += luma;
                    gx += 1;
                }
                gy += 1;
            }
            let mean = sum >> 8;
            let mut i = 0usize;
            while i < 256 {
                if luma_cells[i] > mean {
                    rubric_bits[i >> 6] |= 1u64 << (i & 63);
                }
                i += 1;
            }
        }

        let mut meter_ratios_q16 = [0u16; RUBRIC_METER_SLOTS];
        let mut unknown_mask = 0u32;
        let mut slot = 0usize;
        while slot < RUBRIC_METER_SLOTS {
            let (q, is_unknown) = Self::encode_q16(meters[slot]);
            meter_ratios_q16[slot] = q;
            if is_unknown {
                unknown_mask |= 1u32 << slot;
            }
            slot += 1;
        }
        let (pose_confidence_q16, pose_unknown) = Self::encode_q16(pose_confidence);
        if pose_unknown {
            unknown_mask |= POSE_UNKNOWN_BIT;
        }

        Self {
            schema_version: Self::SCHEMA_VERSION,
            modal_flags,
            unknown_mask,
            pose_confidence_q16,
            rubric_words: 4,
            tick_seq,
            sim_time_ms,
            edge_phash,
            rubric_bits,
            meter_ratios_q16,
        }
    }

    /// hot_path
    ///
    /// Bit-parallel Hamming distance across the 256 spatial rubric bits.
    #[inline]
    pub fn rubric_hamming_distance(&self, other: &Self) -> u32 {
        (self.rubric_bits[0] ^ other.rubric_bits[0]).count_ones()
            + (self.rubric_bits[1] ^ other.rubric_bits[1]).count_ones()
            + (self.rubric_bits[2] ^ other.rubric_bits[2]).count_ones()
            + (self.rubric_bits[3] ^ other.rubric_bits[3]).count_ones()
    }

    /// hot_path
    ///
    /// Sum of absolute Q16 differences across meter slots known in both frames.
    #[inline]
    pub fn known_meter_l1_q16(&self, other: &Self) -> u32 {
        let mut total = 0u32;
        let both_unknown = self.unknown_mask | other.unknown_mask;
        let mut i = 0usize;
        while i < RUBRIC_METER_SLOTS {
            if (both_unknown & (1u32 << i)) == 0 {
                total += self.meter_ratios_q16[i].abs_diff(other.meter_ratios_q16[i]) as u32;
            }
            i += 1;
        }
        total
    }
}

/// Contract of `core.vision.tick-digest`: digest one saved BGRA frame, with no meter readings.
pub struct DigestFrame;

/// A caller-owned BGRA8 frame.
pub struct FrameRequest<'a> {
    pub bgra: &'a [u8],
    pub width: usize,
    pub height: usize,
}

/// Answers [`DigestFrame`].
pub struct FrameDigester;

impl crate::data_service::Capability for DigestFrame {
    const ID: &'static str = "core.vision.tick-digest";
    type Request<'a> = FrameRequest<'a>;
    type Response = TickRubricFrame;
}

impl crate::data_service::CapabilityProvider<DigestFrame> for FrameDigester {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, frame: FrameRequest<'_>) -> TickRubricFrame {
        let meters = [None; RUBRIC_METER_SLOTS];
        TickRubricFrame::from_bgra(
            0,
            0.0,
            0,
            frame.bgra,
            frame.width,
            frame.height,
            meters,
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rubric_frame_captures_spatial_bits_meters_and_unknowns_deterministically() {
        let w = 32usize;
        let h = 32usize;
        let mut frame_a = alloc::vec![0u8; w * h * 4];
        let mut frame_b = alloc::vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                let bright_a = if x < w / 2 { 220u8 } else { 20u8 };
                frame_a[idx] = bright_a;
                frame_a[idx + 1] = bright_a;
                frame_a[idx + 2] = bright_a;
                frame_a[idx + 3] = 255;

                let bright_b = if y >= h / 2 { 220u8 } else { 20u8 };
                frame_b[idx] = bright_b;
                frame_b[idx + 1] = bright_b;
                frame_b[idx + 2] = bright_b;
                frame_b[idx + 3] = 255;
            }
        }

        let mut meters_a = [None; RUBRIC_METER_SLOTS];
        meters_a[0] = Some(0.8);
        meters_a[1] = Some(0.5);
        meters_a[2] = Some(f64::NAN);

        let a = TickRubricFrame::from_bgra(1, 16.0, 0x01, &frame_a, w, h, meters_a, Some(0.9));
        let b = TickRubricFrame::from_bgra(2, 32.0, 0x01, &frame_b, w, h, meters_a, None);

        assert_eq!(a.rubric_hamming_distance(&a), 0);
        assert!(a.rubric_hamming_distance(&b) > 32);
        assert_eq!(a.known_meter_l1_q16(&b), 0);
        // Slots 0 and 1 are known; slots 2..7 are unknown in `a` (`0b1111_1100` = 0xFC).
        assert_eq!(a.unknown_mask & 0xFF, 0xFC);
        assert_eq!(a.unknown_mask & POSE_UNKNOWN_BIT, 0);
        assert_ne!(b.unknown_mask & POSE_UNKNOWN_BIT, 0);
        assert!((TickRubricFrame::decode_q16(a.meter_ratios_q16[0]) - 0.8).abs() < 1e-4);
    }
}
