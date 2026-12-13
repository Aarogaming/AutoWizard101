//! Icon-row gauge: reads a HUD bar drawn as a row of equal icons (Minecraft hearts and hunger)
//! by counting filled half-icons instead of coloured pixels.
//!
//! Why: the pixel-ratio bar gauge divides coloured pixels by the ROI area, so icon outlines,
//! highlights and the gaps between icons pull it low. Live on 2026-12-08 (MC-HUD-SCALE-PIPE-
//! 20261208) 7 of 10 hearts read 0.652 and 7 of 10 drumsticks read 0.573. A half-icon is either
//! drawn or not, so counting halves gives the game's own value (half hearts included).
//!
//! How: the ROI is cut into `icons` equal cells, each into a left and right half. On each row
//! only the pixels between the icon's leftmost and rightmost black outline pixel are counted, so
//! the world behind the HUD is ignored (bright grass behind the drumsticks read every empty icon
//! as full when whole cells were counted). Inside the outline a half is filled when coloured
//! pixels (same luma/chroma rule as the bar gauge) outnumber the dark-gray empty fill.
//!
//! Fails closed: a bad frame or ROI is `Err`. A row with no filled half reads 0.0, so callers
//! must bind these facts to the gameplay phase: a missing HUD is then voided by the phase gate
//! instead of being read as an empty bar.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

use crate::adapter_sensors::SensorRoiRect;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.icon-row-gauge",
        inputs: &["bgra-frame", "roi"],
        outputs: &["ratio"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Binding `orientation` prefix that selects this gauge: `"icon_row:<icons>"`.
pub const ORIENTATION_PREFIX: &str = "icon_row:";
/// Most icons accepted; Minecraft rows have 10, and more than 64 would leave cells too narrow
/// to split at any realistic ROI width.
pub const MAX_ICONS: u32 = 64;

/// One icon-row read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconRowReading {
    /// Filled halves divided by `2 * icons`.
    pub ratio: f64,
    /// Filled half-icons.
    pub filled_halves: u32,
    /// Per icon, `[left, right]` halves of `[fill, empty]` interior pixel counts, for traces.
    pub halves: Vec<[[u32; 2]; 2]>,
}

/// Parses `"icon_row:<icons>"`; anything else is `None`.
pub fn icons_from_orientation(orientation: &str) -> Option<u32> {
    orientation
        .trim()
        .to_ascii_lowercase()
        .strip_prefix(ORIENTATION_PREFIX)?
        .parse()
        .ok()
        .filter(|n| (1..=MAX_ICONS).contains(n))
}

/// Coloured-pixel rule shared with the bar gauge: exact integer Rec.601 `luma > 64` and
/// `chroma > 28`. The cutoffs are heuristic defaults that reject dark background and near-gray
/// pixels; they are not a qualified detector and must be tuned against replay fixtures.
pub fn is_active_pixel(b: u8, g: u8, r: u8) -> bool {
    let (b, g, r) = (u32::from(b), u32::from(g), u32::from(r));
    let luma_x1000 = 299 * r + 587 * g + 114 * b;
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    luma_x1000 > 64_000 && chroma > 28
}

/// Reads a row of `icons` equal icons inside `roi`.
pub fn evaluate_icon_row_bgra(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    roi: SensorRoiRect,
    icons: u32,
) -> Result<IconRowReading, String> {
    let expected = (frame_w as usize)
        .checked_mul(frame_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "frame dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err(format!("bgra len {} != expected {expected}", bgra.len()));
    }
    if !(1..=MAX_ICONS).contains(&icons) || roi.width < icons * 2 || roi.height == 0 {
        return Err(format!(
            "roi {}x{} cannot hold {icons} icons",
            roi.width, roi.height
        ));
    }
    if roi.x + roi.width > frame_w || roi.y + roi.height > frame_h {
        return Err("roi out of frame bounds".into());
    }
    let cell_start = |i: u32| roi.x + i * roi.width / icons;
    let at = |x: u32, y: u32| {
        let p = ((y as usize) * (frame_w as usize) + x as usize) * 4;
        (bgra[p], bgra[p + 1], bgra[p + 2])
    };
    let mut halves = Vec::with_capacity(icons as usize);
    let mut filled_halves = 0u32;
    for i in 0..icons {
        let (x0, x1) = (cell_start(i), cell_start(i + 1));
        let mid = x0 + (x1 - x0) / 2;
        // [side][fill, empty]
        let mut counts = [[0u32; 2]; 2];
        for y in roi.y..roi.y + roi.height {
            // The icon's interior on this row lies between its leftmost and rightmost outline
            // pixel; background (grass, wood, sky) only shows outside the outline.
            let outline: Vec<u32> = (x0..x1)
                .filter(|&x| {
                    let (b, g, r) = at(x, y);
                    is_outline_pixel(b, g, r)
                })
                .collect();
            let (Some(&left), Some(&right)) = (outline.first(), outline.last()) else {
                continue;
            };
            for x in left + 1..right {
                let (b, g, r) = at(x, y);
                let side = usize::from(x >= mid);
                if is_active_pixel(b, g, r) {
                    counts[side][0] += 1;
                } else if is_empty_fill_pixel(b, g, r) {
                    counts[side][1] += 1;
                }
            }
        }
        for side in counts {
            filled_halves += u32::from(side[0] > side[1]);
        }
        halves.push(counts);
    }
    Ok(IconRowReading {
        ratio: f64::from(filled_halves) / f64::from(icons * 2),
        filled_halves,
        halves,
    })
}

/// Icon outline: near-black. Minecraft draws every heart and drumstick, full or empty, with a
/// black border (measured (0..31) per channel on the 2026-12-08 live frame).
fn is_outline_pixel(b: u8, g: u8, r: u8) -> bool {
    b.max(g).max(r) < 40
}

/// Empty-icon fill: dark neutral gray (measured about (64,64,64) inside empty hearts and
/// drumsticks). Brighter grays (stone, snow) and coloured pixels are excluded.
fn is_empty_fill_pixel(b: u8, g: u8, r: u8) -> bool {
    let (hi, lo) = (b.max(g).max(r), b.min(g).min(r));
    (40..=110).contains(&hi) && hi - lo <= 16
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 200;
    const H: u32 = 20;

    /// A 10-icon row over bright green grass: each 20 px cell holds an icon with a black outline
    /// at x 3 and 16 (rows 3..17); the first `halves` half-icons are filled red, the rest dark
    /// gray. The grass between and around icons must not count as fill.
    fn row(halves: u32) -> (Vec<u8>, SensorRoiRect) {
        let mut f = vec![0u8; (W * H * 4) as usize];
        let roi = SensorRoiRect {
            x: 0,
            y: 0,
            width: W,
            height: H,
        };
        for y in 0..H {
            for x in 0..W {
                let (cell, local) = (x / 20, x % 20);
                let inside_rows = (3..17).contains(&y);
                let half = cell * 2 + u32::from(local >= 10);
                let px: [u8; 4] = if !inside_rows || !(3..=16).contains(&local) {
                    [96, 192, 160, 255] // BGRA grass
                } else if local == 3 || local == 16 || y == 3 || y == 16 {
                    [20, 20, 20, 255]
                } else if half < halves {
                    [30, 30, 220, 255] // BGRA red
                } else {
                    [64, 64, 64, 255]
                };
                let i = ((y * W + x) * 4) as usize;
                f[i..i + 4].copy_from_slice(&px);
            }
        }
        (f, roi)
    }

    #[test]
    fn whole_and_half_icons_are_counted_exactly() {
        for halves in [20, 14, 13, 1] {
            let (f, roi) = row(halves);
            let r = evaluate_icon_row_bgra(&f, W, H, roi, 10).unwrap();
            assert_eq!(r.filled_halves, halves, "{:?}", r.halves);
            assert!((r.ratio - f64::from(halves) / 20.0).abs() < 1e-9);
        }
    }

    #[test]
    fn an_empty_row_reads_zero_and_bad_input_is_refused() {
        let (f, roi) = row(0);
        assert_eq!(
            evaluate_icon_row_bgra(&f, W, H, roi, 10).unwrap().ratio,
            0.0
        );
        assert!(evaluate_icon_row_bgra(&f[4..], W, H, roi, 10).is_err());
        assert!(evaluate_icon_row_bgra(&f, W, H, roi, 0).is_err());
        let wide = SensorRoiRect {
            width: W + 1,
            ..roi
        };
        assert!(evaluate_icon_row_bgra(&f, W, H, wide, 10).is_err());
    }

    #[test]
    fn orientation_selects_the_icon_count() {
        assert_eq!(icons_from_orientation("icon_row:10"), Some(10));
        assert_eq!(icons_from_orientation(" ICON_ROW:9 "), Some(9));
        assert_eq!(icons_from_orientation("icon_row:0"), None);
        assert_eq!(icons_from_orientation("icon_row:x"), None);
        assert_eq!(icons_from_orientation("horizontal"), None);
    }
}
