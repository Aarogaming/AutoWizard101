//! Visual invariant mask: finds the screen regions that stay constant while the rest of the
//! frame changes, so UI (menus, HUD, hotbar) can be located by elimination instead of by
//! guessing where it should be.
//!
//! Owns: per-cell luma statistics across a short burst of frames from one window. A cell whose
//! mean luma barely moves across the burst is a UI candidate; a cell that moves is background.
//! The result is only meaningful when enough of the frame actually changed (an animated menu
//! panorama, a moving world); on a static scene everything looks constant, so the mask reports
//! itself inconclusive and callers must not treat any cell as UI (fail closed).
//!
//! Observe-only: it reads frames the caller already captured and sends no input.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

use crate::adapter_sensors::SensorRoiRect;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.visual-invariant",
        inputs: &["bgra-frame-burst"],
        outputs: &["invariant-mask"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Grid edge, matching the 64x64 multi-radix frame so masks line up with its cells.
pub const GRID: usize = 64;
/// A cell is constant when its mean luma range across the burst is at most this many levels.
/// Encoder noise and DWM dithering move flat UI by 1-2 levels; animated backgrounds move tens.
pub const STABLE_RANGE_MAX: u8 = 4;
/// A burst is conclusive only when at least this share of cells changed (per mille). Below it the
/// scene was effectively static and elimination cannot separate UI from background.
pub const MIN_CHANGED_PERMILLE: u16 = 150;
/// Most frames accepted in one burst (about 60 s at 4 fps). The mask keeps only per-cell min/max,
/// so memory does not grow with the count; the cap bounds work per call.
pub const MAX_FRAMES: usize = 256;

/// Per-cell luma range across a burst of frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvariantMask {
    /// Frame width the mask was built for.
    pub width: u32,
    /// Frame height the mask was built for.
    pub height: u32,
    /// Number of frames in the burst.
    pub frames: usize,
    /// `GRID * GRID` row-major max-minus-min of each cell's mean luma.
    pub range: Vec<u8>,
    /// Share of cells (per mille) whose range exceeded [`STABLE_RANGE_MAX`].
    pub changed_permille: u16,
}

impl InvariantMask {
    /// True when enough of the frame changed for "constant" to mean "UI".
    pub fn conclusive(&self) -> bool {
        self.frames >= 2 && self.changed_permille >= MIN_CHANGED_PERMILLE
    }

    /// Whether grid cell `(cx, cy)` stayed constant. Always false on an inconclusive burst.
    pub fn stable(&self, cx: usize, cy: usize) -> bool {
        self.conclusive() && self.range[cy * GRID + cx] <= STABLE_RANGE_MAX
    }

    /// Share of the grid cells overlapping `roi` that stayed constant (0.0 when inconclusive).
    pub fn roi_stable_fraction(&self, roi: SensorRoiRect) -> f64 {
        if !self.conclusive() || roi.width == 0 || roi.height == 0 {
            return 0.0;
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let cx0 = roi.x as usize * GRID / w;
        let cy0 = roi.y as usize * GRID / h;
        let cx1 = ((roi.x + roi.width) as usize * GRID).div_ceil(w).min(GRID);
        let cy1 = ((roi.y + roi.height) as usize * GRID).div_ceil(h).min(GRID);
        let mut total = 0usize;
        let mut stable = 0usize;
        for cy in cy0..cy1 {
            for cx in cx0..cx1 {
                total += 1;
                stable += usize::from(self.stable(cx, cy));
            }
        }
        if total == 0 {
            0.0
        } else {
            stable as f64 / total as f64
        }
    }

    /// One text row per grid row: `#` constant, `.` changing, `?` everywhere when inconclusive.
    pub fn ascii(&self) -> Vec<String> {
        (0..GRID)
            .map(|cy| {
                (0..GRID)
                    .map(|cx| {
                        if !self.conclusive() {
                            '?'
                        } else if self.stable(cx, cy) {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect()
    }
}

/// Mean luma of each of the `GRID * GRID` cells of one BGRA frame.
fn cell_means(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut sum = vec![0u64; GRID * GRID];
    let mut count = vec![0u64; GRID * GRID];
    for y in 0..h {
        let cy = y * GRID / h;
        let row = y * w * 4;
        for x in 0..w {
            let i = row + x * 4;
            // Integer Rec.601 luma (weights 29/150/77 out of 256).
            let l = (29 * u64::from(bgra[i])
                + 150 * u64::from(bgra[i + 1])
                + 77 * u64::from(bgra[i + 2]))
                >> 8;
            let c = cy * GRID + x * GRID / w;
            sum[c] += l;
            count[c] += 1;
        }
    }
    sum.iter()
        .zip(&count)
        .map(|(s, n)| if *n == 0 { 0 } else { (s / n) as u8 })
        .collect()
}

/// Long-exposure composite: the per-pixel mean of the burst, as if every frame were laid on top
/// of the others at equal transparency and flattened. Moving background smears into a blur while
/// constant UI (menu buttons, HUD, text) stays sharp, so the composite is a cleaner input for
/// OCR and control finding than any single frame. Same size and layout as the inputs.
pub fn long_exposure(frames: &[&[u8]], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let expected = (width as usize) * (height as usize) * 4;
    if frames.len() < 2 || frames.len() > MAX_FRAMES {
        return Err(format!(
            "need 2..={MAX_FRAMES} frames, got {}",
            frames.len()
        ));
    }
    let mut sum = vec![0u32; expected];
    for f in frames {
        if f.len() != expected {
            return Err(format!("frame len {} != expected {expected}", f.len()));
        }
        for (s, b) in sum.iter_mut().zip(f.iter()) {
            *s += u32::from(*b);
        }
    }
    let n = frames.len() as u32;
    Ok(sum.into_iter().map(|s| (s / n) as u8).collect())
}

/// Builds the mask from a burst of same-sized BGRA frames.
pub fn invariant_mask(frames: &[&[u8]], width: u32, height: u32) -> Result<InvariantMask, String> {
    let (w, h) = (width as usize, height as usize);
    if frames.len() < 2 || frames.len() > MAX_FRAMES {
        return Err(format!(
            "need 2..={MAX_FRAMES} frames, got {}",
            frames.len()
        ));
    }
    if w < GRID || h < GRID {
        return Err("frame smaller than the 64x64 grid".into());
    }
    let expected = w * h * 4;
    let mut lo = vec![u8::MAX; GRID * GRID];
    let mut hi = vec![0u8; GRID * GRID];
    for f in frames {
        if f.len() != expected {
            return Err(format!("frame len {} != expected {expected}", f.len()));
        }
        for (c, m) in cell_means(f, w, h).into_iter().enumerate() {
            lo[c] = lo[c].min(m);
            hi[c] = hi[c].max(m);
        }
    }
    let range: Vec<u8> = hi.iter().zip(&lo).map(|(a, b)| a - b).collect();
    let changed = range.iter().filter(|r| **r > STABLE_RANGE_MAX).count();
    Ok(InvariantMask {
        width,
        height,
        frames: frames.len(),
        changed_permille: (changed * 1000 / (GRID * GRID)) as u16,
        range,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 128x128 frame: a fixed bright panel in the top-left quarter over a background whose shade
    /// depends on `t` (an animated panorama).
    fn frame(t: u8) -> Vec<u8> {
        let mut f = vec![0u8; 128 * 128 * 4];
        for y in 0..128usize {
            for x in 0..128usize {
                let v = if x < 64 && y < 64 {
                    200
                } else {
                    (t.wrapping_mul(37)).wrapping_add((x + y) as u8)
                };
                f[(y * 128 + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        f
    }

    #[test]
    fn the_constant_panel_survives_while_the_background_is_eliminated() {
        let burst: Vec<Vec<u8>> = (0..5).map(frame).collect();
        let refs: Vec<&[u8]> = burst.iter().map(Vec::as_slice).collect();
        let m = invariant_mask(&refs, 128, 128).unwrap();
        assert!(m.conclusive(), "{}", m.changed_permille);
        assert!(m.stable(5, 5));
        assert!(!m.stable(50, 50));
        let panel = SensorRoiRect {
            x: 0,
            y: 0,
            width: 64,
            height: 64,
        };
        assert_eq!(m.roi_stable_fraction(panel), 1.0);
    }

    #[test]
    fn long_exposure_keeps_the_constant_panel_exact_and_averages_the_background() {
        let burst = [frame(0), frame(1)];
        let refs: Vec<&[u8]> = burst.iter().map(Vec::as_slice).collect();
        let out = long_exposure(&refs, 128, 128).unwrap();
        assert_eq!(out[0], 200);
        let i = (100 * 128 + 100) * 4;
        assert_eq!(
            u32::from(out[i]),
            (u32::from(burst[0][i]) + u32::from(burst[1][i])) / 2
        );
        assert!(long_exposure(&refs[..1], 128, 128).is_err());
    }

    #[test]
    fn a_static_scene_is_inconclusive_so_nothing_counts_as_ui() {
        let burst = [frame(1), frame(1), frame(1)];
        let refs: Vec<&[u8]> = burst.iter().map(Vec::as_slice).collect();
        let m = invariant_mask(&refs, 128, 128).unwrap();
        assert!(!m.conclusive());
        assert!(!m.stable(5, 5));
        assert!(invariant_mask(&refs[..1], 128, 128).is_err());
    }
}
