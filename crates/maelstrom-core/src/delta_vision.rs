#![forbid(unsafe_code)]
//! `delta_vision`: Zero-allocation 16×16 (`[u64; 4]`) sector hysteresis motion gater
//! (`PROP-SENSOR-DEFAULT-01` Active Foveated Capture / "Attention Saccades").
//!
//! Shares the 256-sector `[u64; 4]` spatial bitmask geometry of [`crate::rubric_frame::TickRubricFrame`].
//! Sectors whose mean luma stays within `delta_luma_threshold` for `hysteresis_frames` consecutive
//! frames transition to dormant (`0`), letting downstream OCR and template readers skip static
//! screen regions without missing transient popups or bar drops.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.vision.sector-motion-gate",
        inputs: &["bgra-frame"],
        outputs: &["dirty-sectors"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use serde::{Deserialize, Serialize};

use crate::multi_radix_frame::{TernaryBitPlane64x64, Trit, GRID_CELLS, GRID_SIDE};

/// Number of spatial columns in the foveated sector grid.
pub const DELTA_GRID_COLS: usize = 16;
/// Number of spatial rows in the foveated sector grid.
pub const DELTA_GRID_ROWS: usize = 16;
/// Total sectors (`16 * 16 = 256`, packed into `[u64; 4]`).
pub const DELTA_TOTAL_SECTORS: usize = DELTA_GRID_COLS * DELTA_GRID_ROWS;
/// Default integer luma change (`0..=255`) required to mark a sector active (`~2%` of full scale).
pub const DEFAULT_DELTA_LUMA_THRESHOLD: u8 = 5;
/// Default consecutive static frames required before a sector becomes dormant.
pub const DEFAULT_HYSTERESIS_FRAMES: u32 = 3;

/// Compact zero-heap output of one foveated delta-gating pass.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaGateFrame {
    pub frame_seq: u64,
    /// Packed 256-bit active-sector mask (`bit == 1` means active; `0` means dormant/skip).
    pub packed_mask: [u64; 4],
    pub active_sectors: u16,
    pub dormant_sectors: u16,
    /// Compute savings in permille (`0..=1000`, where `800` = `80.0%` sectors skipped).
    pub savings_permille: u16,
    pub _pad: u16,
}

#[derive(Debug, Clone, Copy)]
struct SectorTracker {
    last_luma: u8,
    frames_static: u32,
    active: bool,
    initialized: bool,
}

impl Default for SectorTracker {
    fn default() -> Self {
        Self {
            last_luma: 0,
            frames_static: 0,
            active: true,
            initialized: false,
        }
    }
}

/// Stateful 256-sector foveated motion gater with deadband hysteresis (`0` heap allocations, `0` clocks).
#[derive(Debug, Clone)]
pub struct DeltaVisionGater {
    sectors: [SectorTracker; DELTA_TOTAL_SECTORS],
    delta_luma_threshold: u8,
    hysteresis_frames: u32,
    frame_seq: u64,
}

impl Default for DeltaVisionGater {
    fn default() -> Self {
        Self::new(DEFAULT_DELTA_LUMA_THRESHOLD, DEFAULT_HYSTERESIS_FRAMES)
    }
}

impl DeltaVisionGater {
    #[must_use]
    pub fn new(delta_luma_threshold: u8, hysteresis_frames: u32) -> Self {
        Self {
            sectors: [SectorTracker::default(); DELTA_TOTAL_SECTORS],
            delta_luma_threshold: delta_luma_threshold.max(1),
            hysteresis_frames: hysteresis_frames.max(1),
            frame_seq: 0,
        }
    }

    /// hot_path
    ///
    /// Evaluates a BGRA8 frame over a 4×4 sample per sector (`64×64` total samples) and updates
    /// the `[u64; 4]` active-sector mask with zero heap allocations.
    pub fn process_bgra(&mut self, bgra: &[u8], width: usize, height: usize) -> DeltaGateFrame {
        self.frame_seq = self.frame_seq.saturating_add(1);
        if width < DELTA_GRID_COLS
            || height < DELTA_GRID_ROWS
            || bgra.len() < width.saturating_mul(height).saturating_mul(4)
        {
            return DeltaGateFrame {
                frame_seq: self.frame_seq,
                packed_mask: [u64::MAX; 4],
                active_sectors: DELTA_TOTAL_SECTORS as u16,
                dormant_sectors: 0,
                savings_permille: 0,
                _pad: 0,
            };
        }

        let mut packed_mask = [0u64; 4];
        let mut active_count = 0u16;

        let mut sy = 0usize;
        while sy < DELTA_GRID_ROWS {
            let y0 = (sy * height) / DELTA_GRID_ROWS;
            let y1 = (((sy + 1) * height) / DELTA_GRID_ROWS).max(y0 + 1);
            let span_y = y1 - y0;
            let mut sx = 0usize;
            while sx < DELTA_GRID_COLS {
                let x0 = (sx * width) / DELTA_GRID_COLS;
                let x1 = (((sx + 1) * width) / DELTA_GRID_COLS).max(x0 + 1);
                let span_x = x1 - x0;

                // Sample 4×4 interior points per sector (16 points -> `>> 4` integer mean).
                let mut luma_acc = 0u32;
                let mut py = 0usize;
                while py < 4 {
                    let y = y0 + ((py * span_y) >> 2).min(span_y - 1);
                    let row_base = y * width * 4;
                    let mut px = 0usize;
                    while px < 4 {
                        let x = x0 + ((px * span_x) >> 2).min(span_x - 1);
                        let idx = row_base + x * 4;
                        let b = bgra[idx] as u32;
                        let g = bgra[idx + 1] as u32;
                        let r = bgra[idx + 2] as u32;
                        luma_acc += (r * 77 + g * 150 + b * 29) >> 8;
                        px += 1;
                    }
                    py += 1;
                }
                let mean_luma = (luma_acc >> 4) as u8;

                let sector_idx = sy * DELTA_GRID_COLS + sx;
                let tracker = &mut self.sectors[sector_idx];
                if !tracker.initialized {
                    tracker.initialized = true;
                    tracker.last_luma = mean_luma;
                    tracker.frames_static = 0;
                    tracker.active = true;
                } else {
                    let diff = mean_luma.abs_diff(tracker.last_luma);
                    tracker.last_luma = mean_luma;
                    if diff >= self.delta_luma_threshold {
                        tracker.frames_static = 0;
                        tracker.active = true;
                    } else {
                        tracker.frames_static = tracker.frames_static.saturating_add(1);
                        if tracker.frames_static >= self.hysteresis_frames {
                            tracker.active = false;
                        }
                    }
                }

                if tracker.active {
                    packed_mask[sector_idx >> 6] |= 1u64 << (sector_idx & 63);
                    active_count += 1;
                }
                sx += 1;
            }
            sy += 1;
        }

        let dormant = (DELTA_TOTAL_SECTORS as u16).saturating_sub(active_count);
        let savings_permille = ((dormant as u32 * 1000) / (DELTA_TOTAL_SECTORS as u32)) as u16;

        DeltaGateFrame {
            frame_seq: self.frame_seq,
            packed_mask,
            active_sectors: active_count,
            dormant_sectors: dormant,
            savings_permille,
            _pad: 0,
        }
    }
}

/// hot_path
///
/// Returns `true` if the pixel rectangle `(roi_x, roi_y, roi_w, roi_h)` intersects at least one
/// active (`1`) sector in the 16×16 `packed_mask` for a `(frame_w, frame_h)` frame.
/// Fails open (`true`) on degenerate dimensions so sensors never silently skip invalid geometry.
#[must_use]
pub const fn roi_overlaps_active_sector(
    packed_mask: &[u64; 4],
    frame_w: u32,
    frame_h: u32,
    roi_x: u32,
    roi_y: u32,
    roi_w: u32,
    roi_h: u32,
) -> bool {
    if frame_w == 0 || frame_h == 0 || roi_w == 0 || roi_h == 0 {
        return true;
    }
    let x_end = roi_x.saturating_add(roi_w).saturating_sub(1);
    let y_end = roi_y.saturating_add(roi_h).saturating_sub(1);

    let mut col0 = ((roi_x as u64) * (DELTA_GRID_COLS as u64) / (frame_w as u64)) as usize;
    let mut col1 = ((x_end as u64) * (DELTA_GRID_COLS as u64) / (frame_w as u64)) as usize;
    let mut row0 = ((roi_y as u64) * (DELTA_GRID_ROWS as u64) / (frame_h as u64)) as usize;
    let mut row1 = ((y_end as u64) * (DELTA_GRID_ROWS as u64) / (frame_h as u64)) as usize;

    if col0 >= DELTA_GRID_COLS {
        col0 = DELTA_GRID_COLS - 1;
    }
    if col1 >= DELTA_GRID_COLS {
        col1 = DELTA_GRID_COLS - 1;
    }
    if row0 >= DELTA_GRID_ROWS {
        row0 = DELTA_GRID_ROWS - 1;
    }
    if row1 >= DELTA_GRID_ROWS {
        row1 = DELTA_GRID_ROWS - 1;
    }

    let mut r = row0;
    while r <= row1 {
        let mut c = col0;
        while c <= col1 {
            let idx = r * DELTA_GRID_COLS + c;
            if (packed_mask[idx >> 6] & (1u64 << (idx & 63))) != 0 {
                return true;
            }
            c += 1;
        }
        r += 1;
    }
    false
}

/// Summary metrics for one neuromorphic Software AER (`Address-Event Representation`) frame pass.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AerPolarityStats {
    /// Monotonic frame sequence processed by [`AerVisionTracker`].
    pub frame_seq: u64,
    /// Count of `64×64` patches that brightened (`+1`, [`Trit::Pos`]).
    pub pos_events: u16,
    /// Count of `64×64` patches that darkened (`-1`, [`Trit::Neg`]).
    pub neg_events: u16,
    /// Count of silent/unchanged patches (`0`, [`Trit::Zero`]).
    pub silent_cells: u16,
    /// Event sparsity in permille (`0..=1000`, e.g. `980` = `98.0%` patches silent).
    pub sparsity_permille: u16,
}

/// Neuromorphic Software AER / DVS (`Dynamic Vision Sensor`) polarity tracker mapping BGRA8 frame
/// deltas `1:1` onto a `64×64` Balanced-Ternary [`TernaryBitPlane64x64`] (`+1` brightened,
/// `-1` darkened, `0` silent) with zero heap allocations.
#[derive(Debug, Clone)]
pub struct AerVisionTracker {
    last_luma: [u8; GRID_CELLS],
    delta_threshold: u8,
    initialized: bool,
    frame_seq: u64,
}

impl Default for AerVisionTracker {
    fn default() -> Self {
        Self::new(DEFAULT_DELTA_LUMA_THRESHOLD)
    }
}

impl AerVisionTracker {
    /// Creates a new `64×64` Software AER tracker firing polarity events when `|Δluma| >= delta_threshold`.
    #[must_use]
    pub const fn new(delta_threshold: u8) -> Self {
        let thresh = if delta_threshold == 0 {
            1
        } else {
            delta_threshold
        };
        Self {
            last_luma: [0u8; GRID_CELLS],
            delta_threshold: thresh,
            initialized: false,
            frame_seq: 0,
        }
    }

    /// hot_path
    ///
    /// Samples center luma across all `64×64` (`4,096`) ViT-aligned patches of `bgra` and writes
    /// signed polarity events (`+1` brightened, `-1` darkened, `0` silent) into `out_plane`.
    pub fn process_bgra_aer(
        &mut self,
        bgra: &[u8],
        width: usize,
        height: usize,
        out_plane: &mut TernaryBitPlane64x64,
    ) -> AerPolarityStats {
        self.frame_seq = self.frame_seq.saturating_add(1);
        *out_plane = TernaryBitPlane64x64::new();

        if width < GRID_SIDE
            || height < GRID_SIDE
            || bgra.len() < width.saturating_mul(height).saturating_mul(4)
        {
            return AerPolarityStats {
                frame_seq: self.frame_seq,
                pos_events: 0,
                neg_events: 0,
                silent_cells: GRID_CELLS as u16,
                sparsity_permille: 1000,
            };
        }

        let mut pos_events = 0u16;
        let mut neg_events = 0u16;
        let thresh = i16::from(self.delta_threshold);

        let mut gy = 0usize;
        while gy < GRID_SIDE {
            let py = ((gy * 2 + 1) * height) / (GRID_SIDE * 2);
            let mut gx = 0usize;
            while gx < GRID_SIDE {
                let px = ((gx * 2 + 1) * width) / (GRID_SIDE * 2);
                let idx = (py * width + px) * 4;
                let b = u32::from(bgra[idx]);
                let g = u32::from(bgra[idx + 1]);
                let r = u32::from(bgra[idx + 2]);
                // ITU-R BT.601 integer luma: (77*R + 150*G + 29*B) >> 8
                let luma = ((77 * r + 150 * g + 29 * b) >> 8) as u8;
                let cell_idx = gy * GRID_SIDE + gx;

                if self.initialized {
                    let prev = self.last_luma[cell_idx];
                    let diff = i16::from(luma) - i16::from(prev);
                    if diff >= thresh {
                        out_plane.set(gx, gy, Trit::Pos);
                        self.last_luma[cell_idx] = luma;
                        pos_events += 1;
                    } else if diff <= -thresh {
                        out_plane.set(gx, gy, Trit::Neg);
                        self.last_luma[cell_idx] = luma;
                        neg_events += 1;
                    }
                } else {
                    self.last_luma[cell_idx] = luma;
                }
                gx += 1;
            }
            gy += 1;
        }
        self.initialized = true;

        let active = pos_events.saturating_add(neg_events);
        let silent = (GRID_CELLS as u16).saturating_sub(active);
        let sparsity_permille = ((u32::from(silent) * 1000) / (GRID_CELLS as u32)) as u16;
        AerPolarityStats {
            frame_seq: self.frame_seq,
            pos_events,
            neg_events,
            silent_cells: silent,
            sparsity_permille,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_vision_gater_sleeps_static_sectors_and_wakes_changed_quadrant() {
        let w = 64usize;
        let h = 64usize;
        let mut bgra = alloc::vec![40u8; w * h * 4];
        let mut gater = DeltaVisionGater::new(5, 3);

        // Frame 1: cold start -> all 256 sectors active
        let f1 = gater.process_bgra(&bgra, w, h);
        assert_eq!(f1.active_sectors, 256);

        // Frames 2..=4 identical -> after 3 static frames all sectors go dormant
        let _ = gater.process_bgra(&bgra, w, h);
        let _ = gater.process_bgra(&bgra, w, h);
        let f4 = gater.process_bgra(&bgra, w, h);
        assert_eq!(f4.active_sectors, 0);
        assert_eq!(f4.savings_permille, 1000);

        // Mutate top-left 16x16 pixels (4x4 = 16 sectors out of 256 -> >90% savings!)
        for y in 0..16 {
            for x in 0..16 {
                let idx = (y * w + x) * 4;
                bgra[idx] = 220;
                bgra[idx + 1] = 220;
                bgra[idx + 2] = 220;
            }
        }
        let f5 = gater.process_bgra(&bgra, w, h);
        assert_eq!(f5.active_sectors, 16);
        assert!(f5.savings_permille >= 900);
        assert_ne!(f5.packed_mask[0] & 0x000F, 0);
    }

    #[test]
    fn software_aer_tracker_emits_signed_ternary_polarity_and_high_static_sparsity() {
        let w = 64usize;
        let h = 64usize;
        let mut bgra = alloc::vec![100u8; w * h * 4];
        let mut aer = AerVisionTracker::new(8);
        let mut plane = TernaryBitPlane64x64::new();

        // Frame 1 seeds baseline luma -> 0 events.
        let s1 = aer.process_bgra_aer(&bgra, w, h, &mut plane);
        assert_eq!(s1.pos_events, 0);
        assert_eq!(s1.neg_events, 0);
        assert_eq!(s1.sparsity_permille, 1000);

        // Brighten cell (2, 3) -> +1 (Pos); darken cell (5, 3) -> -1 (Neg).
        let idx_pos = (3 * w + 2) * 4;
        bgra[idx_pos] = 220;
        bgra[idx_pos + 1] = 220;
        bgra[idx_pos + 2] = 220;

        let idx_neg = (3 * w + 5) * 4;
        bgra[idx_neg] = 10;
        bgra[idx_neg + 1] = 10;
        bgra[idx_neg + 2] = 10;

        let s2 = aer.process_bgra_aer(&bgra, w, h, &mut plane);
        assert_eq!(s2.pos_events, 1);
        assert_eq!(s2.neg_events, 1);
        assert!(s2.sparsity_permille >= 999);
        assert_eq!(plane.get(2, 3), Trit::Pos);
        assert_eq!(plane.get(5, 3), Trit::Neg);
        assert_eq!(plane.get(0, 0), Trit::Zero);
    }
}
