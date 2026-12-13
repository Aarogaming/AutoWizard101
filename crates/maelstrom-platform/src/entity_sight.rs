//! `entity_sight`: finds creatures and other objects on screen against a known background,
//! and turns a screen point into the mouse counts that put it on the crosshair.
//!
//! Owns the first perception step of following, punching or fleeing a mob: *where on screen
//! is something that is not the world's background*. The background model here is the
//! superflat test world (sky above the horizon, grass below), where anything that is neither
//! is an animal, a mob, a player, a dropped item or a placed block. It is not a general
//! detector: on real terrain it would report hills and trees, so callers name the model
//! (`BackgroundModel::Superflat`) and a new terrain needs its own.
//!
//! Aiming uses the camera measured live on 2026-12-09 (P-48): about 0.130 degree per mouse
//! count on both axes, and a pinhole focal length of about 1,040 px on the 2560x1380 client
//! (horizon moved 240 then 267 px for two 100-count pitch steps). Both are parameters, so a
//! recalibration changes data, not code.
//!
//! Fails closed: a frame of the wrong size, or no horizon for the superflat model, gives no
//! blobs, and nothing is aimed at.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

/// Registered so aiming at what the camera sees is an accountable capability.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.entity-sight",
        inputs: &["frame"],
        outputs: &["entity-blobs", "aim-counts"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Degrees the view turns per mouse count, both axes (P-48 live: yaw 0.127 by walking
/// heading, pitch 0.130 by horizon geometry).
pub const DEFAULT_DEG_PER_COUNT: f64 = 0.130;
/// Pinhole focal length in pixels of the 2560x1380 client at the game's FOV 60 (P-48 live).
pub const DEFAULT_FOCAL_PX_AT_2560: f64 = 1_040.0;
/// Window title bar height in captured pixels: the capture includes it, so the crosshair
/// sits at the centre of the area below it (measured: level horizon at row 704 of 1380).
pub const DEFAULT_TITLE_PX: u32 = 30;

/// Which background a frame is judged against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundModel {
    /// Sky above the horizon, grass below (the superflat test world).
    Superflat,
}

/// One connected region that is not background, in frame pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EntityBlob {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// Centre of the region's samples (not of its box).
    pub cx: f64,
    pub cy: f64,
    /// Samples in the region (each a `step x step` patch).
    pub samples: u32,
}

/// The crosshair position in a frame of `width x height` that includes a title bar.
pub fn crosshair(width: u32, height: u32, title_px: u32) -> (f64, f64) {
    (
        f64::from(width) / 2.0,
        f64::from(title_px) + f64::from(height.saturating_sub(title_px)) / 2.0,
    )
}

/// Mouse counts `(dx, dy)` that bring frame point `(px, py)` onto the crosshair: the angle
/// off-centre is `atan(offset / focal)` per axis, divided by degrees per count. The focal
/// length scales with frame width from its 2560-px value.
pub fn counts_to_center(
    px: f64,
    py: f64,
    width: u32,
    height: u32,
    title_px: u32,
    focal_px_at_2560: f64,
    deg_per_count: f64,
) -> (i32, i32) {
    let (cx, cy) = crosshair(width, height, title_px);
    let f = focal_px_at_2560 * f64::from(width) / 2560.0;
    let yaw = ((px - cx) / f).atan().to_degrees();
    let pitch = ((py - cy) / f).atan().to_degrees();
    (
        (yaw / deg_per_count).round() as i32,
        (pitch / deg_per_count).round() as i32,
    )
}

/// Regions of `bgra` that are not background under `model`, largest first.
///
/// Superflat: samples every `width / 320` pixels (so a thumbnail and a full frame give the
/// same answer at their own scale). Below the horizon a sample is background when green
/// clearly dominates (grass: g > r + 12 and g > b + 12); anything else (white wool, pink
/// pig, brown cow, a player's clothes) is a candidate. Above the horizon only warm samples
/// (r > b + 20: hides, pig skin, red combs) are candidates, since sky and clouds are white to
/// blue. The HUD (coordinate text, hotbar, hand) and the crosshair are skipped. Regions of
/// fewer than 3 samples, regions over a sixth of the frame (an open menu), and thin horizontal streaks along the horizon (distance fog), are
/// dropped.
pub fn entity_blobs_bgra(
    bgra: &[u8],
    width: u32,
    height: u32,
    model: BackgroundModel,
) -> Vec<EntityBlob> {
    let (w, h) = (width as usize, height as usize);
    if w < 64 || h < 64 || bgra.len() < w * h * 4 {
        return Vec::new();
    }
    let BackgroundModel::Superflat = model;
    let Some(horizon) = crate::calibration_runner::horizon_row_bgra(bgra, width, height) else {
        return Vec::new();
    };
    let step = (w / 320).max(1);
    let (sw, sh) = (w / step, h / step);
    let (chx, chy) = crosshair(width, height, DEFAULT_TITLE_PX * height / 1380);
    let skip = |x: usize, y: usize| {
        let (fx, fy) = (x as f64 / w as f64, y as f64 / h as f64);
        fy < 0.04
            || fy > 0.90
            || (fx < 0.25 && fy < 0.20)
            || (fx > 0.66 && fy > 0.74)
            // A held item (bell, egg, tool) reaches up to ~0.6 of the height at the right
            // (live 2026-12-10: 1856..2560 x 824..1380 at 2560x1380); never a target.
            || (fx > 0.70 && fy > 0.58)
            || ((x as f64 - chx).abs() < w as f64 * 0.008
                && (y as f64 - chy).abs() < w as f64 * 0.008)
    };
    let mut cand = vec![false; sw * sh];
    for sy in 0..sh {
        let y = sy * step + step / 2;
        for sx in 0..sw {
            let x = sx * step + step / 2;
            if skip(x, y) {
                continue;
            }
            let i = (y * w + x) * 4;
            let (b, g, r) = (
                i32::from(bgra[i]),
                i32::from(bgra[i + 1]),
                i32::from(bgra[i + 2]),
            );
            cand[sy * sw + sx] = if (y as u32) >= horizon {
                !(g > r + 12 && g > b + 12)
            } else {
                r > b + 20
            };
        }
    }
    let mut seen = vec![false; sw * sh];
    let mut blobs = Vec::new();
    for start in 0..sw * sh {
        if seen[start] || !cand[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let (mut n, mut sxs, mut sys) = (0u32, 0f64, 0f64);
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % sw, i / sw);
            n += 1;
            sxs += x as f64;
            sys += y as f64;
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            let mut push = |j: usize| {
                if !seen[j] && cand[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < sw {
                push(i + 1);
            }
            if y > 0 {
                push(i - sw);
            }
            if y + 1 < sh {
                push(i + sw);
            }
        }
        let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
        let fog_streak = bh <= 2 && bw >= 8 * bh;
        // A region over a sixth of the frame is not a creature: it is an open menu (the
        // creative inventory covered 2560x744 live on 2026-12-09) or the view pointed at
        // something that is not the modelled background. Neither can be aimed at.
        let too_big = bw * bh * 6 > sw * sh;
        if n >= 3 && !fog_streak && !too_big {
            let s = step as f64;
            blobs.push(EntityBlob {
                x: (x0 * step) as u32,
                y: (y0 * step) as u32,
                w: (bw * step) as u32,
                h: (bh * step) as u32,
                cx: (sxs / f64::from(n) + 0.5) * s,
                cy: (sys / f64::from(n) + 0.5) * s,
                samples: n,
            });
        }
    }
    blobs.sort_by_key(|b| std::cmp::Reverse(b.samples));
    blobs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sky over grass with a brown "cow" below the horizon and a white "sheep": both found,
    /// largest first, centred where drawn; plain sky over grass gives nothing.
    #[test]
    fn animals_on_superflat_are_found_and_background_is_not() {
        let (w, h) = (640u32, 345u32);
        let mut f = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let px = if y < 176 {
                    [240, 225, 200, 255]
                } else {
                    [70, 175 + ((x ^ y) & 7) as u8, 100, 255]
                };
                f[i..i + 4].copy_from_slice(&px);
            }
        }
        assert!(entity_blobs_bgra(&f, w, h, BackgroundModel::Superflat).is_empty());
        let paint = |f: &mut Vec<u8>, x0: u32, y0: u32, x1: u32, y1: u32, c: [u8; 4]| {
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * w + x) * 4) as usize;
                    f[i..i + 4].copy_from_slice(&c);
                }
            }
        };
        paint(&mut f, 380, 190, 440, 240, [40, 70, 110, 255]); // cow, brown
        paint(&mut f, 250, 200, 280, 222, [225, 225, 225, 255]); // sheep, white
        let blobs = entity_blobs_bgra(&f, w, h, BackgroundModel::Superflat);
        assert_eq!(blobs.len(), 2, "{blobs:?}");
        assert!((blobs[0].cx - 410.0).abs() < 4.0 && (blobs[0].cy - 215.0).abs() < 4.0);
        assert!((blobs[1].cx - 265.0).abs() < 4.0, "{:?}", blobs[1]);
        // An open menu panel covering much of the view is not a target.
        paint(&mut f, 100, 180, 600, 300, [160, 160, 160, 255]);
        let blobs = entity_blobs_bgra(&f, w, h, BackgroundModel::Superflat);
        assert!(blobs.iter().all(|b| b.w < 400), "{blobs:?}");
        // A held item in the lower right (live: 0.725..1.0 x 0.6..1.0 of the frame) is the
        // player's own hand, never a target.
        let mut g = f.clone();
        paint(&mut g, 100, 180, 600, 300, [70, 180, 100, 255]);
        paint(&mut g, 470, 210, 640, 300, [40, 140, 230, 255]); // golden bell, in hand
        let blobs = entity_blobs_bgra(&g, w, h, BackgroundModel::Superflat);
        assert!(blobs.iter().all(|b| b.cx < 0.7 * w as f64), "{blobs:?}");
    }

    /// A point right of the crosshair needs a right turn of atan(offset/f) degrees; the
    /// crosshair itself needs none; the focal length scales with the frame.
    #[test]
    fn counts_to_center_follows_the_pinhole_camera() {
        let (cx, cy) = crosshair(2560, 1380, 30);
        assert_eq!((cx, cy), (1280.0, 705.0));
        assert_eq!(
            counts_to_center(cx, cy, 2560, 1380, 30, 1040.0, 0.13),
            (0, 0)
        );
        // 1040 px right is 45 degrees: 346 counts.
        let (dx, dy) = counts_to_center(cx + 1040.0, cy, 2560, 1380, 30, 1040.0, 0.13);
        assert_eq!((dx, dy), (346, 0));
        // Half-size frame, same angle.
        let (cxh, cyh) = crosshair(1280, 690, 15);
        assert_eq!(
            counts_to_center(cxh + 520.0, cyh - 520.0, 1280, 690, 15, 1040.0, 0.13),
            (346, -346)
        );
    }

    /// Prints blobs and aim counts for saved frames: `MAELSTROM_SIGHT_FRAMES="a.bgra|b.bgra"`
    /// (2560x1380).
    #[test]
    #[ignore = "diagnostic over saved live frames"]
    fn entity_sight_diagnostic() {
        let Ok(list) = std::env::var("MAELSTROM_SIGHT_FRAMES") else {
            return;
        };
        for p in list.split('|') {
            let f = std::fs::read(p).unwrap();
            let blobs = entity_blobs_bgra(&f, 2560, 1380, BackgroundModel::Superflat);
            println!(
                "{p}: horizon {:?}",
                crate::calibration_runner::horizon_row_bgra(&f, 2560, 1380)
            );
            for b in blobs.iter().take(6) {
                let aim = counts_to_center(
                    b.cx,
                    b.cy,
                    2560,
                    1380,
                    DEFAULT_TITLE_PX,
                    DEFAULT_FOCAL_PX_AT_2560,
                    DEFAULT_DEG_PER_COUNT,
                );
                println!(
                    "  {}x{} at {},{} centre {:.0},{:.0} samples {} aim {aim:?}",
                    b.w, b.h, b.x, b.y, b.cx, b.cy, b.samples
                );
            }
        }
    }
}
