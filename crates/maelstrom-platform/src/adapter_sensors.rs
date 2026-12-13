//! `adapter_sensors`: Game-neutral BGRA8 sensor evaluators for `AdapterManifest`
//! (`BarGauge` chroma/luma fill ratio + `OcrRegion` WinRT OCR, `PROP-FACTS-01`).
//!
//! Owns: turning manifest sensor declarations plus a supplied frame into typed
//! candidate facts. It does not own capture, input, leases or qualification; the
//! caller supplies a verified frame and ROI rects. It enforces `PROP-FACTS-01`
//! and the offline adapter-qualification boundary (`PROP-ATTACH-01`,
//! `PROP-KEYMAP-01`), and fails closed: missing/invalid ROIs and unsupported
//! sensor kinds become `SensorFactValue::Unknown`, while ROI resolution rejects
//! unknown anchors or scale modes instead of guessing a rectangle.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.sensors.manifest-evaluate",
        inputs: &["bgra-frame", "adapter-manifest"],
        outputs: &["sensor-facts"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::BTreeMap;

use maelstrom_core::adapter_manifest::{AdapterManifest, SensorBinding};
use maelstrom_core::data_hub::ContextBudget;
use maelstrom_core::delta_vision::{roi_overlaps_active_sector, DeltaVisionGater};
use maelstrom_core::signal_cv::{HysteresisConfig, HysteresisMonitor};
use serde::{Deserialize, Serialize};

/// Pixel-space rectangle inside one BGRA frame. Produced by `resolve_hud_roi`,
/// which clamps to frame bounds; direct callers must supply an in-bounds rect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorRoiRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Typed candidate reading. `Unknown` is first-class: a failed or unsupported
/// read never fabricates a fact and never grants action authority.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum SensorFactValue {
    Ratio(f64),
    Text(String),
    Matched { matched: bool, confidence: f64 },
    Unknown(String),
}

/// Computes normalized Rec.601 luminance gradient edge density `[0.0, 1.0]` inside `roi`.
/// Low-texture flat regions return near `0.0`; textured regions return higher density (`> 0.05`).
pub fn compute_roi_luma_edge_density_bgra(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    roi: SensorRoiRect,
) -> Result<f64, String> {
    let expected = (frame_w as usize)
        .checked_mul(frame_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "frame dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err(format!("bgra len {} != expected {expected}", bgra.len()));
    }
    if roi.width < 2
        || roi.height < 2
        || roi.x + roi.width > frame_w
        || roi.y + roi.height > frame_h
    {
        return Err("roi out of frame bounds or smaller than 2x2".into());
    }
    let luma_at = |px: u32, py: u32| -> f64 {
        let i = ((py * frame_w + px) * 4) as usize;
        0.114 * f64::from(bgra[i]) + 0.587 * f64::from(bgra[i + 1]) + 0.299 * f64::from(bgra[i + 2])
    };
    let mut strong_edges = 0usize;
    let mut samples = 0usize;
    for y in roi.y..(roi.y + roi.height - 1) {
        for x in roi.x..(roi.x + roi.width - 1) {
            let c = luma_at(x, y);
            let gx = (luma_at(x + 1, y) - c).abs();
            let gy = (luma_at(x, y + 1) - c).abs();
            if gx + gy >= 24.0 {
                strong_edges += 1;
            }
            samples += 1;
        }
    }
    Ok(if samples == 0 {
        0.0
    } else {
        strong_edges as f64 / samples as f64
    })
}

/// Computes an active pixel ratio `[0.0, 1.0]` inside `roi` using Rec.601 luma/chroma thresholding.
pub fn evaluate_bar_gauge_bgra(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    roi: SensorRoiRect,
) -> Result<f64, String> {
    let expected = (frame_w as usize)
        .checked_mul(frame_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "frame dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err(format!("bgra len {} != expected {expected}", bgra.len()));
    }
    if roi.width == 0
        || roi.height == 0
        || roi.x + roi.width > frame_w
        || roi.y + roi.height > frame_h
    {
        return Err("roi out of frame bounds".into());
    }

    let mut active = 0usize;
    let total = (roi.width as usize) * (roi.height as usize);
    for dy in 0..roi.height {
        let row_base = ((roi.y + dy) as usize) * (frame_w as usize) * 4;
        for dx in 0..roi.width {
            let idx = row_base + ((roi.x + dx) as usize) * 4;
            // Exact integer Rec.601 `luma > 64 && chroma > 28`; the cutoffs are heuristic and
            // must be tuned against replay fixtures (see `icon_gauge::is_active_pixel`).
            if crate::icon_gauge::is_active_pixel(bgra[idx], bgra[idx + 1], bgra[idx + 2]) {
                active += 1;
            }
        }
    }
    Ok(active as f64 / total as f64)
}

/// Ratio for a non-orb `bar_gauge` binding: an `"icon_row:<N>"` orientation counts filled
/// half-icons (`icon_gauge`); any other orientation uses the pixel-ratio bar gauge.
pub fn evaluate_line_gauge_bgra(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    roi: SensorRoiRect,
    orientation: &str,
) -> Result<f64, String> {
    match crate::icon_gauge::icons_from_orientation(orientation) {
        Some(icons) => {
            crate::icon_gauge::evaluate_icon_row_bgra(bgra, frame_w, frame_h, roi, icons)
                .map(|r| r.ratio)
        }
        None => evaluate_bar_gauge_bgra(bgra, frame_w, frame_h, roi),
    }
}

/// Crops `roi` from `bgra` and runs `winrt_ocr::recognize_bgra_text`.
pub fn evaluate_ocr_region_bgra(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    roi: SensorRoiRect,
) -> Result<String, String> {
    let expected = (frame_w as usize)
        .checked_mul(frame_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "frame dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err(format!("bgra len {} != expected {expected}", bgra.len()));
    }
    if roi.width == 0
        || roi.height == 0
        || roi.x + roi.width > frame_w
        || roi.y + roi.height > frame_h
    {
        return Err("roi out of frame bounds".into());
    }
    let mut crop = Vec::with_capacity((roi.width as usize) * (roi.height as usize) * 4);
    for dy in 0..roi.height {
        let start = (((roi.y + dy) as usize) * (frame_w as usize) + (roi.x as usize)) * 4;
        let end = start + (roi.width as usize) * 4;
        crop.extend_from_slice(&bgra[start..end]);
    }
    let res = crate::winrt_ocr::recognize_bgra_text(&crop, roi.width, roi.height)?;
    Ok(res.text.trim().to_string())
}

/// Dominant hue channel for circular liquid orb gauges (`orientation = "orb-red" | "orb-blue" | "orb-green"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrbHue {
    Red,
    Blue,
    Green,
}

impl OrbHue {
    /// Parses a manifest `BarGauge.orientation` value into an [`OrbHue`] when orb mode is declared.
    pub fn from_orientation(orientation: &str) -> Option<Self> {
        match orientation.trim().to_ascii_lowercase().as_str() {
            "orb-red" => Some(Self::Red),
            "orb-blue" => Some(Self::Blue),
            "orb-green" => Some(Self::Green),
            _ => None,
        }
    }
}

/// Pixel-space geometry of a dynamically located circular liquid orb inside one BGRA frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedOrbGeometry {
    pub center_x: u32,
    pub center_y: u32,
    pub radius: u32,
    pub waterline_y: u32,
    pub liquid_pixels: usize,
}

/// Combined fill ratio and located orb geometry returned by [`evaluate_orb_gauge_bgra`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OrbGaugeMeasurement {
    pub ratio: f64,
    pub orb: DetectedOrbGeometry,
}

/// Maximum exported HUD crop dimensions (bounded review artifact written by `--qualify-pack`).
pub const MAX_HUD_EXPORT_CROP_W: u32 = 640;
pub const MAX_HUD_EXPORT_CROP_H: u32 = 480;

fn is_orb_liquid_pixel(r: i32, g: i32, b: i32, hue: OrbHue) -> bool {
    match hue {
        // Red/crimson orb liquid (including glossy top pink-red highlight; rejects warm tan wood/white sky).
        OrbHue::Red => {
            (r >= 85 && (r - b) >= 35 && (r - g) >= 35)
                || (r >= 200 && (r - g) >= 25 && (r - b) >= 20)
        }
        // Royal-blue to indigo-violet orb liquid (rejects white sky, yellow text, and orange backgrounds).
        OrbHue::Blue => b >= 75 && (b - g) >= 25 && (b + 20) >= r,
        // Green/yellow-green orb liquid.
        OrbHue::Green => g >= 85 && (g - b) >= 35 && (g + 20) >= r,
    }
}

/// Yellow numeric HUD overlay pixels (e.g. W101 globe numbers) excluded from fill chords.
fn is_yellow_overlay_digit(r: i32, g: i32, b: i32) -> bool {
    r >= 165 && g >= 145 && b <= 95
}

fn is_dark_orb_rim(r: i32, g: i32, b: i32) -> bool {
    r <= 48 && g <= 48 && b <= 48
}

/// Dynamically locates a circular liquid orb inside `roi` and measures its vertical waterline fill
/// ratio `[0.0, 1.0]`.
///
/// # Fail-Closed Semantics (`P1-REV3-GLOBES`)
/// - Uniform / blank ROIs (`max_luma - min_luma < 12.0`, e.g., all-white or all-black frames) fail
///   closed with `Err("hud-absent-uniform-roi")` instead of reporting `0.0`.
/// - ROIs with insufficient hue-matched liquid pixels (`< 32` pixels or no dense liquid row) fail
///   closed with `Err("hud-orb-not-detected")` instead of reporting `0.0`.
/// - Excludes bright yellow overlay digits from chord sampling so centered numbers do not bias fill.
pub fn evaluate_orb_gauge_bgra(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    roi: SensorRoiRect,
    hue: OrbHue,
) -> Result<OrbGaugeMeasurement, String> {
    let expected = (frame_w as usize)
        .checked_mul(frame_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "frame dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err(format!("bgra len {} != expected {expected}", bgra.len()));
    }
    if roi.width < 8
        || roi.height < 8
        || roi.x + roi.width > frame_w
        || roi.y + roi.height > frame_h
    {
        return Err("roi out of frame bounds or smaller than 8x8".into());
    }

    let mut lum_min = 255.0_f64;
    let mut lum_max = 0.0_f64;
    let mut total_liq = 0usize;
    let mut liq_rows: Vec<(u32, u32, u32, usize)> = Vec::new();

    for y in roi.y..(roi.y + roi.height) {
        let row_base = (y as usize) * (frame_w as usize) * 4;
        let mut min_x = u32::MAX;
        let mut max_x = 0u32;
        let mut row_cnt = 0usize;
        for x in roi.x..(roi.x + roi.width) {
            let idx = row_base + (x as usize) * 4;
            let b = i32::from(bgra[idx]);
            let g = i32::from(bgra[idx + 1]);
            let r = i32::from(bgra[idx + 2]);
            let luma = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
            if luma < lum_min {
                lum_min = luma;
            }
            if luma > lum_max {
                lum_max = luma;
            }
            if is_orb_liquid_pixel(r, g, b, hue) {
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                row_cnt += 1;
                total_liq += 1;
            }
        }
        // Require at least 6 hue-matched pixels on a row to suppress isolated specular/noise flecks.
        if row_cnt >= 6 {
            liq_rows.push((y, min_x, max_x, row_cnt));
        }
    }

    if lum_max - lum_min < 12.0 {
        return Err("hud-absent-uniform-roi".into());
    }
    if total_liq < 32 || liq_rows.is_empty() {
        return Err("hud-orb-not-detected".into());
    }

    let Some(&(_best_y, lx0, lx1, _)) = liq_rows.iter().max_by_key(|r| r.3) else {
        return Err("hud-orb-not-detected".into());
    };
    let cx = f64::from(lx0 + lx1) * 0.5;
    let diam = f64::from((lx1.saturating_sub(lx0) + 1).max(16));
    let rad = diam * 0.5;
    let top_liq = liq_rows[0].0;
    let bot_liq = liq_rows[liq_rows.len() - 1].0;

    // Probe upward from top_liq near cx through any dark empty upper interior and dark top bezel
    // rim, recording the highest connected dark row (stopping once non-dark background is reached
    // after seeing the rim/empty glass).
    let search_top = roi
        .y
        .max((f64::from(bot_liq) - diam * 1.15).round().max(0.0) as u32);
    let cx_i = cx.round() as u32;
    let probe_x0 = roi.x.max(cx_i.saturating_sub(6));
    let probe_x1 = (roi.x + roi.width - 1).min(cx_i.saturating_add(6));
    let mut top_rim: Option<u32> = None;
    let mut non_dark_after_rim = 0u32;
    for y in (search_top..=top_liq).rev() {
        let row_base = (y as usize) * (frame_w as usize) * 4;
        let mut dark_hits = 0usize;
        for x in probe_x0..=probe_x1 {
            let idx = row_base + (x as usize) * 4;
            if is_dark_orb_rim(
                i32::from(bgra[idx + 2]),
                i32::from(bgra[idx + 1]),
                i32::from(bgra[idx]),
            ) {
                dark_hits += 1;
            }
        }
        if dark_hits >= 4 {
            top_rim = Some(y);
            non_dark_after_rim = 0;
        } else if top_rim.is_some() {
            non_dark_after_rim += 1;
            if non_dark_after_rim >= 2 {
                break;
            }
        }
    }

    let cy = match top_rim {
        Some(rim_y) => f64::from(rim_y) + rad,
        None => {
            if f64::from(bot_liq.saturating_sub(top_liq)) >= diam * 0.85 {
                f64::from(top_liq + bot_liq) * 0.5
            } else {
                f64::from(bot_liq) - rad
            }
        }
    };

    // Measure vertical waterline across the inner 85% disk [cy - 0.85*rad, cy + 0.85*rad].
    let inner_r = rad * 0.85;
    let y_top = roi.y.max((cy - inner_r).round().max(0.0) as u32);
    let y_bot = (roi.y + roi.height - 1).min((cy + inner_r).round().max(0.0) as u32);
    let mut waterline_y: Option<u32> = None;
    for y in y_top..=y_bot {
        let dy = f64::from(y) - cy;
        let half_w = (inner_r * inner_r - dy * dy).max(0.0).sqrt();
        let rx0 = roi.x.max((cx - half_w).round().max(0.0) as u32);
        let rx1 = (roi.x + roi.width - 1).min((cx + half_w).round().max(0.0) as u32);
        let row_base = (y as usize) * (frame_w as usize) * 4;
        let mut chord_liq = 0usize;
        let mut chord_tot = 0usize;
        for x in rx0..=rx1 {
            let idx = row_base + (x as usize) * 4;
            let b = i32::from(bgra[idx]);
            let g = i32::from(bgra[idx + 1]);
            let r = i32::from(bgra[idx + 2]);
            if is_yellow_overlay_digit(r, g, b) {
                continue;
            }
            chord_tot += 1;
            if is_orb_liquid_pixel(r, g, b, hue) {
                chord_liq += 1;
            }
        }
        // >= 25% of non-text circular chord hue-matched identifies the top liquid waterline row.
        if chord_tot >= 4 && chord_liq * 4 >= chord_tot {
            waterline_y = Some(y);
            break;
        }
    }

    let Some(wl_y) = waterline_y else {
        return Err("hud-orb-not-detected".into());
    };

    // Shape checks: hue-matched scenery is not an orb. On the live P1-REV3-GLOBES frame
    // (.local/p1-revision3-8676/hud-before.png at 2544x1372) the real globes span 0.67-0.76 of
    // their search ROI's short side, with 0-3% liquid in the ring 1.15r-1.45r around them. With
    // the same ROIs moved over orange scenery and the potion row, the "orb" spanned 0.90-1.0 of the
    // ROI with 7-51% ring liquid and read 0.52-1.0 instead of failing. A located orb must fit inside
    // its search window with margin, and its surrounding ring must be mostly free of liquid hue.
    let roi_short = f64::from(roi.width.min(roi.height));
    if diam > roi_short * 0.85 {
        return Err("hud-orb-not-detected: candidate fills search roi".into());
    }
    let (mut ring_total, mut ring_liquid) = (0usize, 0usize);
    for y in roi.y..(roi.y + roi.height) {
        let row_base = (y as usize) * (frame_w as usize) * 4;
        for x in roi.x..(roi.x + roi.width) {
            let dist = (f64::from(x) - cx).hypot(f64::from(y) - cy);
            if dist < rad * 1.15 || dist > rad * 1.45 {
                continue;
            }
            let idx = row_base + (x as usize) * 4;
            ring_total += 1;
            if is_orb_liquid_pixel(
                i32::from(bgra[idx + 2]),
                i32::from(bgra[idx + 1]),
                i32::from(bgra[idx]),
                hue,
            ) {
                ring_liquid += 1;
            }
        }
    }
    // More than 15% liquid just outside the circle means the colour continues past the "rim".
    if ring_total == 0 || ring_liquid * 100 > ring_total * 15 {
        return Err("hud-orb-not-detected: liquid hue extends past orb rim".into());
    }
    // A disk leaves the corners of its bounding square (beyond 1.08r) mostly empty; a square
    // patch fills them. The live globes measured 7-16% corner liquid, a filled square ~100%.
    let (mut corner_total, mut corner_liquid) = (0usize, 0usize);
    let sq_y0 = roi.y.max((cy - rad).round().max(0.0) as u32);
    let sq_y1 = (roi.y + roi.height - 1).min((cy + rad).round().max(0.0) as u32);
    let sq_x0 = roi.x.max((cx - rad).round().max(0.0) as u32);
    let sq_x1 = (roi.x + roi.width - 1).min((cx + rad).round().max(0.0) as u32);
    for y in sq_y0..=sq_y1 {
        let row_base = (y as usize) * (frame_w as usize) * 4;
        for x in sq_x0..=sq_x1 {
            if (f64::from(x) - cx).hypot(f64::from(y) - cy) <= rad * 1.08 {
                continue;
            }
            let idx = row_base + (x as usize) * 4;
            corner_total += 1;
            if is_orb_liquid_pixel(
                i32::from(bgra[idx + 2]),
                i32::from(bgra[idx + 1]),
                i32::from(bgra[idx]),
                hue,
            ) {
                corner_liquid += 1;
            }
        }
    }
    if corner_total > 0 && corner_liquid * 2 > corner_total {
        return Err("hud-orb-not-detected: candidate is not round".into());
    }
    let span = f64::from(y_bot.saturating_sub(y_top).max(1));
    let ratio = (f64::from(y_bot.saturating_sub(wl_y)) / span).clamp(0.0, 1.0);
    Ok(OrbGaugeMeasurement {
        ratio,
        orb: DetectedOrbGeometry {
            center_x: cx.round().clamp(0.0, f64::from(frame_w - 1)) as u32,
            center_y: cy.round().clamp(0.0, f64::from(frame_h - 1)) as u32,
            radius: rad.round().max(1.0) as u32,
            waterline_y: wl_y,
            liquid_pixels: total_liq,
        },
    })
}

/// Computes a bounded review crop rectangle (capped at [`MAX_HUD_EXPORT_CROP_W`] ×
/// [`MAX_HUD_EXPORT_CROP_H`]) covering lower-left globe ROIs (`hud.health` / `hud.mana`) when
/// present, or the clamped bounding box of resolved ROIs otherwise.
pub fn compute_bounded_hud_export_crop(
    frame_w: u32,
    frame_h: u32,
    rois: &BTreeMap<String, SensorRoiRect>,
) -> Option<SensorRoiRect> {
    if frame_w == 0 || frame_h == 0 {
        return None;
    }
    let has_globe_roi = rois.contains_key("hud.health") || rois.contains_key("hud.mana");
    let (mut x1, mut y1, mut x2, mut y2) = if has_globe_roi {
        let base_w = 500u32.min(frame_w);
        let base_h = 350u32.min(frame_h);
        (0u32, frame_h.saturating_sub(base_h), base_w, frame_h)
    } else if let Some(first) = rois.values().next() {
        (
            first.x,
            first.y,
            first.x.saturating_add(first.width),
            first.y.saturating_add(first.height),
        )
    } else {
        let base_w = 500u32.min(frame_w);
        let base_h = 350u32.min(frame_h);
        (0u32, frame_h.saturating_sub(base_h), base_w, frame_h)
    };

    for (key, r) in rois {
        if has_globe_roi && key != "hud.health" && key != "hud.mana" && key != "fishing.energyOrb" {
            continue;
        }
        x1 = x1.min(r.x);
        y1 = y1.min(r.y);
        x2 = x2.max(r.x.saturating_add(r.width));
        y2 = y2.max(r.y.saturating_add(r.height));
    }
    x1 = x1.min(frame_w - 1);
    y1 = y1.min(frame_h - 1);
    let width = x2
        .min(frame_w)
        .saturating_sub(x1)
        .clamp(1, MAX_HUD_EXPORT_CROP_W.min(frame_w - x1));
    let height = y2
        .min(frame_h)
        .saturating_sub(y1)
        .clamp(1, MAX_HUD_EXPORT_CROP_H.min(frame_h - y1));
    Some(SensorRoiRect {
        x: x1,
        y: y1,
        width,
        height,
    })
}

/// Writes a bounded top-down 32-bit BGRA uncompressed `.bmp` crop from `bgra` to `out_path`
/// without any external image-codec dependency. Rejects non-`.bmp` paths and `..` traversal segments.
pub fn write_bgra_crop_bmp(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    crop: SensorRoiRect,
    out_path: &std::path::Path,
) -> Result<SensorRoiRect, String> {
    if out_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| !e.eq_ignore_ascii_case("bmp"))
        .unwrap_or(true)
    {
        return Err("export_hud_crop_path must end with .bmp".into());
    }
    if out_path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("export_hud_crop_path must not contain '..' segments".into());
    }
    let expected = (frame_w as usize)
        .checked_mul(frame_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "frame dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err(format!("bgra len {} != expected {expected}", bgra.len()));
    }
    if crop.width == 0
        || crop.height == 0
        || crop.width > MAX_HUD_EXPORT_CROP_W
        || crop.height > MAX_HUD_EXPORT_CROP_H
        || crop.x + crop.width > frame_w
        || crop.y + crop.height > frame_h
    {
        return Err("crop rect out of bounds or exceeds bounded export limit".into());
    }

    let pixel_bytes = (crop.width as u32)
        .checked_mul(crop.height)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "crop byte size overflow".to_string())?;
    let file_size = 54u32
        .checked_add(pixel_bytes)
        .ok_or_else(|| "bmp file size overflow".to_string())?;

    let mut buf = Vec::with_capacity(file_size as usize);
    // BITMAPFILEHEADER (14 bytes)
    buf.extend_from_slice(b"BM");
    buf.extend_from_slice(&file_size.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER (40 bytes), negative biHeight encodes top-down scanline order.
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(crop.width as i32).to_le_bytes());
    buf.extend_from_slice(&(-(crop.height as i32)).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    buf.extend_from_slice(&pixel_bytes.to_le_bytes());
    buf.extend_from_slice(&2835i32.to_le_bytes()); // 72 DPI
    buf.extend_from_slice(&2835i32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());

    for dy in 0..crop.height {
        let start = (((crop.y + dy) as usize) * (frame_w as usize) + (crop.x as usize)) * 4;
        let end = start + (crop.width as usize) * 4;
        buf.extend_from_slice(&bgra[start..end]);
    }

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create hud crop dir {}: {e}", parent.display()))?;
        }
    }
    std::fs::write(out_path, &buf)
        .map_err(|e| format!("write hud crop {}: {e}", out_path.display()))?;
    Ok(crop)
}

/// Evaluates all `BarGauge` (including circular `orb-red`/`orb-blue`/`orb-green` gauges) and
/// `OcrRegion` sensors declared in `manifest.provides_data`, returning both typed readings and
/// dynamically located orb geometries for any orb sensors.
pub fn evaluate_manifest_sensors_detailed(
    manifest: &AdapterManifest,
    rois: &BTreeMap<String, SensorRoiRect>,
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
) -> (
    BTreeMap<String, SensorFactValue>,
    BTreeMap<String, DetectedOrbGeometry>,
) {
    let mut out = BTreeMap::new();
    let mut orbs = BTreeMap::new();
    for (fact_id, sensor) in &manifest.provides_data {
        let val = match sensor {
            SensorBinding::BarGauge {
                roi_key,
                orientation,
                ..
            } => match rois.get(roi_key) {
                Some(&roi) => {
                    if let Some(hue) = OrbHue::from_orientation(orientation) {
                        match evaluate_orb_gauge_bgra(bgra, frame_w, frame_h, roi, hue) {
                            Ok(measured) => {
                                orbs.insert(fact_id.clone(), measured.orb);
                                SensorFactValue::Ratio(measured.ratio)
                            }
                            Err(e) => SensorFactValue::Unknown(e),
                        }
                    } else {
                        match evaluate_line_gauge_bgra(bgra, frame_w, frame_h, roi, orientation) {
                            Ok(ratio) => SensorFactValue::Ratio(ratio),
                            Err(e) => SensorFactValue::Unknown(e),
                        }
                    }
                }
                None => SensorFactValue::Unknown(format!("missing-roi:{roi_key}")),
            },
            SensorBinding::OcrRegion { roi_key, .. } => match rois.get(roi_key) {
                Some(&roi) => match evaluate_ocr_region_bgra(bgra, frame_w, frame_h, roi) {
                    // Fail closed: an empty or whitespace-only OCR string is not a measured text
                    // fact and must report Unknown so qualification never counts blank OCR as ok.
                    Ok(txt) if !txt.trim().is_empty() => SensorFactValue::Text(txt),
                    Ok(_) => SensorFactValue::Unknown("ocr-empty-text".into()),
                    Err(e) => SensorFactValue::Unknown(e),
                },
                None => SensorFactValue::Unknown(format!("missing-roi:{roi_key}")),
            },
            _ => SensorFactValue::Unknown("unsupported-sensor-kind".into()),
        };
        out.insert(fact_id.clone(), val);
    }
    // Phase gate: a fact bound to phases is only valid when the same frame shows evidence of one
    // of them. Without this, a bar gauge measures whatever pixels sit under its ROI (the main
    // menu's terrain read as full health on 2026-12-07, MC-L1-MAINMENU-NEGATIVE-20261207).
    if manifest
        .provides_data
        .values()
        .any(|b| !binding_phases(b).is_empty())
    {
        let references = detect_phase_references(rois, bgra, frame_w, frame_h, 0);
        gate_phase_bound_facts(
            manifest,
            &mut out,
            &references,
            0,
            DEFAULT_MAX_REFERENCE_AGE_MS,
        );
        orbs.retain(|fact, _| matches!(out.get(fact), Some(SensorFactValue::Ratio(_))));
    }
    (out, orbs)
}

/// Longest allowed gap between a reading and the phase reference that vouches for it. Ten
/// Minecraft ticks (50 ms each): long enough to span one capture-plus-evaluate pass, short enough
/// that a menu opened since the last confirmed gameplay frame invalidates cached vitals.
pub const DEFAULT_MAX_REFERENCE_AGE_MS: u64 = 500;

/// Minimum [`SlotRowEvidence::score`] that counts as a visible hotbar. Calibrated on live
/// Minecraft Bedrock frames at 2560x1380 (see `examples/hud_phase_probe.rs` and
/// `docs/coordination/LIVE_QUALIFICATION_RECORD.md`, MC-PHASE-GATE-20261207).
pub const GAMEPLAY_SLOT_ROW_MIN_SCORE: f64 = 2.0;

/// Phase evidence by convention: `(phase, roi_key, slots)`. A pack opts in by declaring the ROI
/// and putting the phase in a binding's `phases`; a phase with no evidence here never confirms,
/// so its facts stay `Unknown` (fail closed).
const PHASE_EVIDENCE: &[(&str, &str, u32)] = &[("gameplay", "hud.hotbar", 9)];

/// When a phase was last seen, in the caller's clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhaseReference {
    /// Phase name as used in `SensorBinding` `phases`.
    pub phase: String,
    /// Time of the frame that showed the evidence.
    pub observed_at_ms: u64,
}

/// Periodic-edge evidence for a row of equal slots (a hotbar).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SlotRowEvidence {
    /// Boundary edge energy divided by (midpoint edge energy + 1).
    pub score: f64,
    /// Mean absolute horizontal luma step at the boundaries.
    pub boundary_energy: f64,
    /// Same windowed peak taken at slot midpoints; evenly spaced terrain edges hit both.
    pub midpoint_energy: f64,
}

/// Scores how strongly `roi` shows `slots` equal cells side by side: vertical edges should peak
/// at every `width / slots` boundary and stay low at slot midpoints. Terrain and menus have edges
/// everywhere, so boundary and midpoint windows see the same energy and the score stays near 1.
pub fn slot_row_evidence_bgra(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    roi: SensorRoiRect,
    slots: u32,
) -> Result<SlotRowEvidence, String> {
    let expected = (frame_w as usize) * (frame_h as usize) * 4;
    if bgra.len() != expected {
        return Err(format!("bgra len {} != expected {expected}", bgra.len()));
    }
    if slots < 2
        || roi.width < slots * 4
        || roi.height == 0
        || roi.x + roi.width > frame_w
        || roi.y + roi.height > frame_h
    {
        return Err("slot row roi out of bounds or too small".into());
    }
    let luma = |x: u32, y: u32| -> i32 {
        let i = ((y as usize) * (frame_w as usize) + x as usize) * 4;
        (29 * i32::from(bgra[i]) + 150 * i32::from(bgra[i + 1]) + 77 * i32::from(bgra[i + 2])) >> 8
    };
    let mut column = vec![0f64; roi.width as usize];
    for dx in 1..roi.width {
        let mut sum = 0i64;
        for dy in 0..roi.height {
            let (x, y) = (roi.x + dx, roi.y + dy);
            sum += i64::from((luma(x, y) - luma(x - 1, y)).abs());
        }
        column[dx as usize] = sum as f64 / f64::from(roi.height);
    }
    let pitch = f64::from(roi.width) / f64::from(slots);
    // Strongest column edge within +-2 px of `at`, so a 1-2 px misregistration still lands.
    let peak = |at: f64| {
        let c = at.round() as i64;
        (c - 2..=c + 2)
            .filter(|&x| x >= 1 && x < i64::from(roi.width))
            .map(|x| column[x as usize])
            .fold(0.0, f64::max)
    };
    let boundary_energy =
        (1..slots).map(|k| peak(f64::from(k) * pitch)).sum::<f64>() / f64::from(slots - 1);
    let midpoint_energy = (0..slots)
        .map(|k| peak((f64::from(k) + 0.5) * pitch))
        .sum::<f64>()
        / f64::from(slots);
    // +1 luma step keeps a flat cell interior from dividing by zero.
    let score = boundary_energy / (midpoint_energy + 1.0);
    Ok(SlotRowEvidence {
        score,
        boundary_energy,
        midpoint_energy,
    })
}

/// Detects which phases this frame shows evidence of, stamping them with `observed_at_ms`.
pub fn detect_phase_references(
    rois: &BTreeMap<String, SensorRoiRect>,
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    observed_at_ms: u64,
) -> Vec<PhaseReference> {
    PHASE_EVIDENCE
        .iter()
        .filter(|(_, roi_key, slots)| {
            rois.get(*roi_key).is_some_and(|roi| {
                slot_row_evidence_bgra(bgra, frame_w, frame_h, *roi, *slots)
                    .is_ok_and(|e| e.score >= GAMEPLAY_SLOT_ROW_MIN_SCORE)
            })
        })
        .map(|(phase, _, _)| PhaseReference {
            phase: (*phase).to_string(),
            observed_at_ms,
        })
        .collect()
}

fn binding_phases(binding: &SensorBinding) -> &[String] {
    match binding {
        SensorBinding::OcrRegion { phases, .. }
        | SensorBinding::BarGauge { phases, .. }
        | SensorBinding::TemplateMatch { phases, .. }
        | SensorBinding::AudioCue { phases, .. }
        | SensorBinding::AdapterHook { phases, .. } => phases,
    }
}

/// Replaces every phase-bound reading with `Unknown` unless a reference for one of its phases
/// lies within `max_age_ms` of `observed_at_ms` (either side). Facts with no `phases` pass
/// through unchanged.
pub fn gate_phase_bound_facts(
    manifest: &AdapterManifest,
    readings: &mut BTreeMap<String, SensorFactValue>,
    references: &[PhaseReference],
    observed_at_ms: u64,
    max_age_ms: u64,
) {
    for (fact_id, binding) in &manifest.provides_data {
        let phases = binding_phases(binding);
        if phases.is_empty() {
            continue;
        }
        let Some(value) = readings.get_mut(fact_id) else {
            continue;
        };
        if matches!(value, SensorFactValue::Unknown(_)) {
            continue;
        }
        let nearest = references
            .iter()
            .filter(|r| phases.contains(&r.phase))
            .map(|r| r.observed_at_ms.abs_diff(observed_at_ms))
            .min();
        let verdict = match nearest {
            None => Some(format!("phase-unconfirmed:{}", phases.join("|"))),
            Some(age) if age > max_age_ms => Some(format!("stale-reference:{age}ms")),
            Some(_) => None,
        };
        if let Some(reason) = verdict {
            *value = SensorFactValue::Unknown(reason);
        }
    }
}

/// Evaluates all `BarGauge` and `OcrRegion` sensors declared in `manifest.provides_data`.
pub fn evaluate_manifest_sensors(
    manifest: &AdapterManifest,
    rois: &BTreeMap<String, SensorRoiRect>,
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
) -> BTreeMap<String, SensorFactValue> {
    evaluate_manifest_sensors_detailed(manifest, rois, bgra, frame_w, frame_h).0
}

/// Anchored logical-pixel ROI specification from `games/<id>/hud-calib.json`.
///
/// Owns geometry only: offsets are in logical GUI units relative to `anchor`,
/// and the scale mode converts them to frame pixels. It grants no observation
/// or action authority; `resolve_hud_roi` fails closed on unknown anchors or
/// scale modes instead of returning a guessed rectangle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HudRoiSpec {
    pub anchor: String,
    pub dx: f64,
    pub dy: f64,
    pub dw: f64,
    pub dh: f64,
    pub scale_mode: String,
    pub reference_width: u32,
    pub reference_height: u32,
    pub ui_scale: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum HudCalibEntry {
    Anchored {
        anchor: String,
        dx: f64,
        dy: f64,
        dw: f64,
        dh: f64,
        #[serde(default, rename = "scaleMode")]
        scale_mode: String,
        #[serde(default = "default_reference_width", rename = "referenceWidth")]
        reference_width: u32,
        #[serde(default = "default_reference_height", rename = "referenceHeight")]
        reference_height: u32,
        #[serde(default, rename = "uiScale")]
        ui_scale: Option<u32>,
    },
    Normalized {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
}

#[derive(Debug, Deserialize)]
struct HudCalibDocument {
    #[serde(default)]
    hud: BTreeMap<String, HudCalibEntry>,
}

// 1280x720 is the neutral reference frame used by existing W101/Dodge packs;
// calibration files may override it explicitly.
fn default_reference_width() -> u32 {
    1280
}

fn default_reference_height() -> u32 {
    720
}

/// Resolves the scale factor for `minecraft-gui`, `height-ratio` and `fit-aspect` ROIs.
/// Precondition: finite frame dimensions. Unknown modes fail closed with `Err`.
/// This is a pure function: no capture, input or host state is read.
pub fn resolve_hud_scale(
    spec: &HudRoiSpec,
    frame_w: u32,
    frame_h: u32,
    explicit_ui_scale: Option<u32>,
) -> Result<f64, String> {
    match spec.scale_mode.as_str() {
        "minecraft-gui" => {
            // Minecraft GUI uses integer scale steps derived from a 320x240
            // logical viewport; steps outside 1..4 are not a supported HUD
            // layout, so clamp rather than extrapolate a new layout.
            let inferred = std::cmp::min(frame_w / 320, frame_h / 240);
            let chosen = explicit_ui_scale
                .or(spec.ui_scale)
                .unwrap_or(inferred)
                .clamp(1, 4);
            Ok(chosen as f64)
        }
        "height-ratio" => {
            let reference = if spec.reference_height == 0 {
                720
            } else {
                spec.reference_height
            };
            Ok(frame_h as f64 / reference as f64)
        }
        "fit-aspect" => {
            let ref_w = if spec.reference_width == 0 {
                1280
            } else {
                spec.reference_width
            };
            let ref_h = if spec.reference_height == 0 {
                720
            } else {
                spec.reference_height
            };
            Ok((frame_w as f64 / ref_w as f64).min(frame_h as f64 / ref_h as f64))
        }
        "proportional" | "" => Ok(1.0),
        other => Err(format!("unsupported ROI scale mode '{other}'")),
    }
}

/// Resolves an anchored logical-pixel ROI to a pixel rect inside the frame.
/// Preconditions: positive frame dimensions, finite spec offsets and a known
/// anchor/scale mode. Postcondition: the rect is non-empty and clamped to the
/// frame. Any violation is an error; no partial or guessed rect is returned.
pub fn resolve_hud_roi(
    spec: &HudRoiSpec,
    frame_w: u32,
    frame_h: u32,
    explicit_ui_scale: Option<u32>,
) -> Result<SensorRoiRect, String> {
    if frame_w == 0 || frame_h == 0 {
        return Err("frame dimensions must be positive".into());
    }
    let scale = resolve_hud_scale(spec, frame_w, frame_h, explicit_ui_scale)?;
    if !scale.is_finite() || scale <= 0.0 {
        return Err("resolved ROI scale must be finite and positive".into());
    }
    let (ox, oy) = match spec.anchor.as_str() {
        "top-left" => (0.0, 0.0),
        "top-right" => (frame_w as f64, 0.0),
        "bottom-left" => (0.0, frame_h as f64),
        "bottom-right" => (frame_w as f64, frame_h as f64),
        "bottom-center" => (frame_w as f64 * 0.5, frame_h as f64),
        "center" => (frame_w as f64 * 0.5, frame_h as f64 * 0.5),
        other => return Err(format!("unsupported ROI anchor '{other}'")),
    };
    let x1_f = ox + spec.dx * scale;
    let y1_f = oy + spec.dy * scale;
    let x2_f = ox + (spec.dx + spec.dw) * scale;
    let y2_f = oy + (spec.dy + spec.dh) * scale;
    if ![x1_f, y1_f, x2_f, y2_f].iter().all(|v| v.is_finite()) {
        return Err("ROI coordinates must be finite".into());
    }
    let x1 = (x1_f.floor() as i64).clamp(0, frame_w as i64 - 1) as u32;
    let y1 = (y1_f.floor() as i64).clamp(0, frame_h as i64 - 1) as u32;
    let x2 = (x2_f.ceil() as i64).clamp(x1 as i64, frame_w as i64) as u32;
    let y2 = (y2_f.ceil() as i64).clamp(y1 as i64, frame_h as i64) as u32;
    if x2 <= x1 || y2 <= y1 {
        return Err("ROI resolved to an empty rect".into());
    }
    Ok(SensorRoiRect {
        x: x1,
        y: y1,
        width: x2 - x1,
        height: y2 - y1,
    })
}

/// Parses a `hud-calib.json` document into pixel ROIs for the given frame.
/// Entries become manifest ROI keys as `hud.<entry>` to match `provides_data.roi_key`.
/// Fails closed on malformed JSON, an empty HUD map, or any unsupported entry;
/// an entry error names its ROI key so calibration can be corrected precisely.
pub fn parse_hud_calib_rois(
    json: &str,
    frame_w: u32,
    frame_h: u32,
    explicit_ui_scale: Option<u32>,
) -> Result<BTreeMap<String, SensorRoiRect>, String> {
    let doc: HudCalibDocument =
        serde_json::from_str(json).map_err(|e| format!("invalid hud-calib JSON: {e}"))?;
    if doc.hud.is_empty() {
        return Err("hud-calib contains no ROI entries".into());
    }
    let mut out = BTreeMap::new();
    for (key, entry) in doc.hud {
        let spec = match entry {
            HudCalibEntry::Anchored {
                anchor,
                dx,
                dy,
                dw,
                dh,
                scale_mode,
                reference_width,
                reference_height,
                ui_scale,
            } => HudRoiSpec {
                anchor,
                dx,
                dy,
                dw,
                dh,
                scale_mode: if scale_mode.is_empty() {
                    "proportional".to_string()
                } else {
                    scale_mode
                },
                reference_width,
                reference_height,
                ui_scale,
            },
            HudCalibEntry::Normalized {
                x,
                y,
                width,
                height,
            } => {
                if ![x, y, width, height].iter().all(|v| v.is_finite())
                    || x < 0.0
                    || y < 0.0
                    || width <= 0.0
                    || height <= 0.0
                    || x + width > 1.0001
                    || y + height > 1.0001
                {
                    return Err(format!(
                        "ROI '{key}': normalized coordinates must be finite and within [0, 1]"
                    ));
                }
                HudRoiSpec {
                    anchor: "top-left".to_string(),
                    dx: x * frame_w as f64,
                    dy: y * frame_h as f64,
                    dw: width * frame_w as f64,
                    dh: height * frame_h as f64,
                    scale_mode: "proportional".to_string(),
                    reference_width: frame_w,
                    reference_height: frame_h,
                    ui_scale: None,
                }
            }
        };
        let roi = resolve_hud_roi(&spec, frame_w, frame_h, explicit_ui_scale)
            .map_err(|e| format!("ROI '{key}': {e}"))?;
        out.insert(format!("hud.{key}"), roi);
    }
    Ok(out)
}

/// Registered BGRA8 template image used by `SensorBinding::TemplateMatch` (`PROP-SENSOR-DEFAULT-01`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateAssetBgra {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Per-tick telemetry and candidate facts emitted by [`FoveatedSensorSupervisor`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoveatedSensorTickReport {
    pub readings: BTreeMap<String, SensorFactValue>,
    /// Low-bar / allostasis gates tripped on `BarGauge` facts (`fact_id -> gate_active`).
    pub hysteresis_gates: BTreeMap<String, bool>,
    pub active_sectors: u16,
    pub savings_permille: u16,
    pub roi_reads: usize,
    pub cached_reused: usize,
    pub budget_throttled: bool,
}

/// Stateful foveated sensor evaluator combining `DeltaVisionGater` ("Attention Saccades"),
/// `ContextBudget` per-tick caps, `HysteresisMonitor` allostasis gates, `winrt_ocr`, and
/// `maelstrom_reflex::template_finder::find_template_bgra` (`PROP-FACTS-01`,
/// `PROP-SENSOR-DEFAULT-01`, `PROP-HYSTERESIS-01`).
#[derive(Debug, Clone)]
pub struct FoveatedSensorSupervisor {
    delta_gater: DeltaVisionGater,
    budget: ContextBudget,
    hysteresis_cfg: HysteresisConfig,
    templates: BTreeMap<String, TemplateAssetBgra>,
    hysteresis_monitors: BTreeMap<String, HysteresisMonitor>,
    cached_readings: BTreeMap<String, (u64, SensorFactValue)>,
    /// Last time each phase showed evidence, in the `evaluate_tick` clock.
    phase_seen_ms: BTreeMap<String, u64>,
}

impl Default for FoveatedSensorSupervisor {
    fn default() -> Self {
        Self::new(ContextBudget::default(), HysteresisConfig::default())
    }
}

impl FoveatedSensorSupervisor {
    pub fn new(budget: ContextBudget, hysteresis_cfg: HysteresisConfig) -> Self {
        Self {
            delta_gater: DeltaVisionGater::default(),
            budget,
            hysteresis_cfg,
            templates: BTreeMap::new(),
            hysteresis_monitors: BTreeMap::new(),
            cached_readings: BTreeMap::new(),
            phase_seen_ms: BTreeMap::new(),
        }
    }

    /// Registers an in-memory BGRA8 template asset for `SensorBinding::TemplateMatch`.
    pub fn register_template(
        &mut self,
        template_id: impl Into<String>,
        width: u32,
        height: u32,
        bgra: Vec<u8>,
    ) -> Result<(), String> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "template dimensions overflow".to_string())?;
        if width < 4 || height < 4 || bgra.len() != expected {
            return Err(format!(
                "invalid template BGRA dimensions {width}x{height} (len={}, expected={expected})",
                bgra.len()
            ));
        }
        self.templates.insert(
            template_id.into(),
            TemplateAssetBgra {
                width,
                height,
                bgra,
            },
        );
        Ok(())
    }

    /// Evaluates manifest sensors on `bgra`, skipping dormant ROIs whose cached reading is still
    /// within `ContextBudget::max_staleness_ms` and enforcing `max_roi_reads_per_tick`.
    pub fn evaluate_tick(
        &mut self,
        manifest: &AdapterManifest,
        rois: &BTreeMap<String, SensorRoiRect>,
        bgra: &[u8],
        frame_w: u32,
        frame_h: u32,
        now_ms: u64,
    ) -> FoveatedSensorTickReport {
        let gate = self
            .delta_gater
            .process_bgra(bgra, frame_w as usize, frame_h as usize);
        let mut readings = BTreeMap::new();
        let mut hysteresis_gates = BTreeMap::new();
        let mut roi_reads = 0usize;
        let mut cached_reused = 0usize;
        let mut budget_throttled = false;

        let max_age_ms = self.budget.max_staleness_ms.max(0.0) as u64;

        for (idx, (fact_id, sensor)) in manifest.provides_data.iter().enumerate() {
            if idx >= self.budget.max_facts_per_tick {
                budget_throttled = true;
                readings.insert(
                    fact_id.clone(),
                    SensorFactValue::Unknown("context-budget-facts-cap".into()),
                );
                continue;
            }

            let fresh_cached = self.cached_readings.get(fact_id).and_then(|(ts, val)| {
                (now_ms.saturating_sub(*ts) <= max_age_ms).then(|| val.clone())
            });

            let val = match sensor {
                SensorBinding::BarGauge {
                    roi_key,
                    orientation,
                    ..
                } => match rois.get(roi_key) {
                    Some(&roi) => {
                        let sector_woke = roi_overlaps_active_sector(
                            &gate.packed_mask,
                            frame_w,
                            frame_h,
                            roi.x,
                            roi.y,
                            roi.width,
                            roi.height,
                        );
                        if !sector_woke {
                            if let Some(cached) = fresh_cached {
                                cached_reused += 1;
                                if let SensorFactValue::Ratio(r) = cached {
                                    let mon = self
                                        .hysteresis_monitors
                                        .entry(fact_id.clone())
                                        .or_insert_with(|| {
                                            HysteresisMonitor::new(self.hysteresis_cfg)
                                        });
                                    hysteresis_gates
                                        .insert(fact_id.clone(), mon.update(r, now_ms as f64));
                                }
                                readings.insert(fact_id.clone(), cached);
                                continue;
                            }
                        }
                        if roi_reads >= self.budget.max_roi_reads_per_tick {
                            budget_throttled = true;
                            fresh_cached.unwrap_or_else(|| {
                                SensorFactValue::Unknown("context-budget-roi-cap".into())
                            })
                        } else {
                            roi_reads += 1;
                            match evaluate_line_gauge_bgra(bgra, frame_w, frame_h, roi, orientation)
                            {
                                Ok(ratio) => {
                                    let mon = self
                                        .hysteresis_monitors
                                        .entry(fact_id.clone())
                                        .or_insert_with(|| {
                                            HysteresisMonitor::new(self.hysteresis_cfg)
                                        });
                                    let tripped = mon.update(ratio, now_ms as f64);
                                    hysteresis_gates.insert(fact_id.clone(), tripped);
                                    let fv = SensorFactValue::Ratio(ratio);
                                    self.cached_readings
                                        .insert(fact_id.clone(), (now_ms, fv.clone()));
                                    fv
                                }
                                Err(e) => SensorFactValue::Unknown(e),
                            }
                        }
                    }
                    None => SensorFactValue::Unknown(format!("missing-roi:{roi_key}")),
                },
                SensorBinding::OcrRegion { roi_key, .. } => match rois.get(roi_key) {
                    Some(&roi) => {
                        let sector_woke = roi_overlaps_active_sector(
                            &gate.packed_mask,
                            frame_w,
                            frame_h,
                            roi.x,
                            roi.y,
                            roi.width,
                            roi.height,
                        );
                        if !sector_woke {
                            if let Some(cached) = fresh_cached {
                                cached_reused += 1;
                                readings.insert(fact_id.clone(), cached);
                                continue;
                            }
                        }
                        if roi_reads >= self.budget.max_roi_reads_per_tick {
                            budget_throttled = true;
                            fresh_cached.unwrap_or_else(|| {
                                SensorFactValue::Unknown("context-budget-roi-cap".into())
                            })
                        } else {
                            roi_reads += 1;
                            match evaluate_ocr_region_bgra(bgra, frame_w, frame_h, roi) {
                                Ok(txt) => {
                                    let fv = SensorFactValue::Text(txt);
                                    self.cached_readings
                                        .insert(fact_id.clone(), (now_ms, fv.clone()));
                                    fv
                                }
                                Err(e) => SensorFactValue::Unknown(e),
                            }
                        }
                    }
                    None => SensorFactValue::Unknown(format!("missing-roi:{roi_key}")),
                },
                SensorBinding::TemplateMatch {
                    template_id,
                    min_confidence,
                    ..
                } => match self.templates.get(template_id) {
                    Some(tpl) => {
                        if gate.active_sectors == 0 {
                            if let Some(cached) = fresh_cached {
                                cached_reused += 1;
                                readings.insert(fact_id.clone(), cached);
                                continue;
                            }
                        }
                        if roi_reads >= self.budget.max_roi_reads_per_tick {
                            budget_throttled = true;
                            fresh_cached.unwrap_or_else(|| {
                                SensorFactValue::Unknown("context-budget-roi-cap".into())
                            })
                        } else {
                            roi_reads += 1;
                            let hit = maelstrom_reflex::template_finder::find_template_bgra(
                                bgra,
                                frame_w as usize,
                                frame_h as usize,
                                &tpl.bgra,
                                tpl.width as usize,
                                tpl.height as usize,
                                &[1.0],
                                *min_confidence,
                            );
                            let fv = match hit {
                                Some(m) => SensorFactValue::Matched {
                                    matched: true,
                                    confidence: (m.confidence * 10_000.0).round() / 10_000.0,
                                },
                                None => SensorFactValue::Matched {
                                    matched: false,
                                    confidence: 0.0,
                                },
                            };
                            self.cached_readings
                                .insert(fact_id.clone(), (now_ms, fv.clone()));
                            fv
                        }
                    }
                    None => SensorFactValue::Unknown(format!("missing-template:{template_id}")),
                },
                _ => SensorFactValue::Unknown("unsupported-sensor-kind".into()),
            };

            readings.insert(fact_id.clone(), val);
        }

        // Phase gate across ticks: remember when each phase was last seen, and void phase-bound
        // readings (including cached ones) once that reference is older than the allowed gap.
        for r in detect_phase_references(rois, bgra, frame_w, frame_h, now_ms) {
            self.phase_seen_ms.insert(r.phase, r.observed_at_ms);
        }
        let references: Vec<PhaseReference> = self
            .phase_seen_ms
            .iter()
            .map(|(phase, &at)| PhaseReference {
                phase: phase.clone(),
                observed_at_ms: at,
            })
            .collect();
        gate_phase_bound_facts(
            manifest,
            &mut readings,
            &references,
            now_ms,
            DEFAULT_MAX_REFERENCE_AGE_MS,
        );
        hysteresis_gates
            .retain(|fact, _| matches!(readings.get(fact), Some(SensorFactValue::Ratio(_))));

        FoveatedSensorTickReport {
            readings,
            hysteresis_gates,
            active_sectors: gate.active_sectors,
            savings_permille: gate.savings_permille,
            roi_reads,
            cached_reused,
            budget_throttled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GATED: &str = r#"{
        "schema_version": 1, "game_id": "minecraft", "pack_revision": "t",
        "provides_data": {
            "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hud.hearts", "orientation": "horizontal", "phases": ["gameplay"] },
            "free": { "kind": "bar_gauge", "roi_key": "hud.hearts", "orientation": "horizontal" }
        }
    }"#;

    /// 200x60 frame: red hearts bar on top, below it a 180x20 hotbar of 9 gray cells with dark
    /// 2 px separators (`hotbar = true`) or blocky terrain with 7 px tiles (`hotbar = false`).
    fn phase_frame(hotbar: bool) -> (Vec<u8>, BTreeMap<String, SensorRoiRect>) {
        let (w, h) = (200u32, 60u32);
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let (b, g, r) = if y < 10 && x < 90 {
                    (10, 10, 220)
                } else if hotbar && (30..50).contains(&y) && (10..190).contains(&x) {
                    let v = if (x - 10) % 20 < 2 { 30 } else { 140 };
                    (v, v, v)
                } else {
                    // Terrain: one random shade per 7x7 tile.
                    let tile = (x / 7) * 131 + (y / 7) * 17;
                    let seed = tile.wrapping_mul(2_654_435_761).rotate_left(5);
                    let v = 60 + (seed % 120) as u8;
                    (v / 3, v, v / 2)
                };
                bgra[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
        let mut rois = BTreeMap::new();
        let rect = |x, y, width, height| SensorRoiRect {
            x,
            y,
            width,
            height,
        };
        rois.insert("hud.hearts".into(), rect(0, 0, 90, 10));
        rois.insert("hud.hotbar".into(), rect(10, 30, 180, 20));
        (bgra, rois)
    }

    #[test]
    fn slot_row_evidence_separates_a_hotbar_from_blocky_terrain() {
        let (on, rois) = phase_frame(true);
        let (off, _) = phase_frame(false);
        let roi = rois["hud.hotbar"];
        let yes = slot_row_evidence_bgra(&on, 200, 60, roi, 9).unwrap();
        let no = slot_row_evidence_bgra(&off, 200, 60, roi, 9).unwrap();
        assert!(yes.score >= GAMEPLAY_SLOT_ROW_MIN_SCORE, "{yes:?}");
        assert!(no.score < GAMEPLAY_SLOT_ROW_MIN_SCORE, "{no:?}");
    }

    #[test]
    fn phase_bound_vitals_need_a_visible_hotbar_and_free_facts_do_not() {
        let manifest = AdapterManifest::from_json(GATED).unwrap();
        let (menu, rois) = phase_frame(false);
        let facts = evaluate_manifest_sensors(&manifest, &rois, &menu, 200, 60);
        assert_eq!(
            facts["vital.health_ratio"],
            SensorFactValue::Unknown("phase-unconfirmed:gameplay".into())
        );
        assert!(matches!(facts["free"], SensorFactValue::Ratio(_)));
        let (world, _) = phase_frame(true);
        let facts = evaluate_manifest_sensors(&manifest, &rois, &world, 200, 60);
        assert!(matches!(facts["vital.health_ratio"], SensorFactValue::Ratio(r) if r > 0.9));
    }

    #[test]
    fn a_reference_older_than_the_limit_makes_the_reading_stale() {
        let manifest = AdapterManifest::from_json(GATED).unwrap();
        let refs = [PhaseReference {
            phase: "gameplay".into(),
            observed_at_ms: 1_000,
        }];
        let mut readings = BTreeMap::from([(
            "vital.health_ratio".to_string(),
            SensorFactValue::Ratio(0.5),
        )]);
        gate_phase_bound_facts(&manifest, &mut readings, &refs, 1_500, 500);
        assert_eq!(readings["vital.health_ratio"], SensorFactValue::Ratio(0.5));
        gate_phase_bound_facts(&manifest, &mut readings, &refs, 1_501, 500);
        assert_eq!(
            readings["vital.health_ratio"],
            SensorFactValue::Unknown("stale-reference:501ms".into())
        );
    }

    #[test]
    fn the_supervisor_voids_cached_vitals_once_the_hotbar_reference_ages_out() {
        let manifest = AdapterManifest::from_json(GATED).unwrap();
        let (world, rois) = phase_frame(true);
        let (menu, _) = phase_frame(false);
        let mut sup = FoveatedSensorSupervisor::default();
        let r = sup.evaluate_tick(&manifest, &rois, &world, 200, 60, 100);
        assert!(matches!(
            r.readings["vital.health_ratio"],
            SensorFactValue::Ratio(_)
        ));
        let r = sup.evaluate_tick(&manifest, &rois, &menu, 200, 60, 400);
        assert!(matches!(
            r.readings["vital.health_ratio"],
            SensorFactValue::Ratio(_)
        ));
        let r = sup.evaluate_tick(&manifest, &rois, &menu, 200, 60, 700);
        assert_eq!(
            r.readings["vital.health_ratio"],
            SensorFactValue::Unknown("stale-reference:600ms".into())
        );
    }

    #[test]
    fn evaluates_bar_gauge_and_missing_roi_unknown_semantics() {
        let manifest = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "provides_data": {
                    "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hud.hearts", "orientation": "horizontal" },
                    "vital.hunger_ratio": { "kind": "bar_gauge", "roi_key": "hud.hunger", "orientation": "horizontal" }
                }
            }"#,
        )
        .unwrap();

        // 16x4 BGRA frame: left half bright red (active), right half dark gray (empty).
        let (w, h) = (16u32, 4u32);
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                if x < 8 {
                    bgra[idx] = 10;
                    bgra[idx + 1] = 10;
                    bgra[idx + 2] = 220;
                    bgra[idx + 3] = 255;
                } else {
                    bgra[idx] = 30;
                    bgra[idx + 1] = 30;
                    bgra[idx + 2] = 30;
                    bgra[idx + 3] = 255;
                }
            }
        }

        let mut rois = BTreeMap::new();
        rois.insert(
            "hud.hearts".into(),
            SensorRoiRect {
                x: 0,
                y: 0,
                width: 16,
                height: 4,
            },
        );
        let facts = evaluate_manifest_sensors(&manifest, &rois, &bgra, w, h);
        match facts.get("vital.health_ratio").unwrap() {
            SensorFactValue::Ratio(r) => assert!((*r - 0.5).abs() < 1e-6),
            other => panic!("expected Ratio, got {other:?}"),
        }
        assert!(matches!(
            facts.get("vital.hunger_ratio").unwrap(),
            SensorFactValue::Unknown(_)
        ));
    }

    fn minecraft_spec() -> HudRoiSpec {
        HudRoiSpec {
            anchor: "bottom-center".into(),
            dx: -91.0,
            dy: -39.0,
            dw: 81.0,
            dh: 9.0,
            scale_mode: "minecraft-gui".into(),
            reference_width: 1280,
            reference_height: 720,
            ui_scale: None,
        }
    }

    #[test]
    fn minecraft_gui_scale_is_inferred_and_clamped() {
        let spec = minecraft_spec();
        assert_eq!(resolve_hud_scale(&spec, 1920, 1080, None).unwrap(), 4.0);
        assert_eq!(resolve_hud_scale(&spec, 1280, 720, None).unwrap(), 3.0);
        assert_eq!(resolve_hud_scale(&spec, 1920, 1080, Some(9)).unwrap(), 4.0);
        assert_eq!(resolve_hud_scale(&spec, 1920, 1080, Some(0)).unwrap(), 1.0);
    }

    #[test]
    fn resolves_minecraft_hearts_roi_against_bottom_center_anchor() {
        let roi = resolve_hud_roi(&minecraft_spec(), 1920, 1080, None).unwrap();
        assert_eq!(
            roi,
            SensorRoiRect {
                x: 596,
                y: 924,
                width: 324,
                height: 36,
            }
        );
    }

    /// Normalized `{x, y, width, height}` entries scale with the frame, coordinates outside
    /// `[0, 1]` are rejected, and `games/w101/hud-calib.json` bottom-left-anchored globe search
    /// ROIs enclose Codex's measured live W101 globe centers at `2544x1372`.
    #[test]
    fn parses_normalized_hud_calib_entries_and_rejects_out_of_range() {
        let normalized_doc = r#"{
            "schemaVersion": 1,
            "gameId": "sample",
            "hud": {
                "health": { "x": 0.015, "y": 0.80, "width": 0.055, "height": 0.14 }
            }
        }"#;
        for (w, h) in [(1280u32, 720u32), (1920, 1080)] {
            let rois = parse_hud_calib_rois(normalized_doc, w, h, None).expect("norm hud-calib");
            let health = rois["hud.health"];
            let near = |px: u32, frac: f64, dim: u32| (px as f64 - frac * dim as f64).abs() < 1.0;
            assert!(
                near(health.x, 0.015, w) && near(health.y, 0.80, h),
                "{health:?}"
            );
            assert!(
                near(health.x + health.width, 0.070, w) && near(health.y + health.height, 0.94, h),
                "{health:?}"
            );
        }

        // Verify games/w101/hud-calib.json encloses live P1-REV3-GLOBES centers (75,1251) and (148,1288) at 2544x1372.
        let w101 = include_str!("../../../games/w101/hud-calib.json");
        let rois_2544 = parse_hud_calib_rois(w101, 2544, 1372, None).expect("w101 2544x1372");
        let h_rect = rois_2544["hud.health"];
        let m_rect = rois_2544["hud.mana"];
        assert!(
            h_rect.x <= 75
                && 75 < h_rect.x + h_rect.width
                && h_rect.y <= 1251
                && 1251 < h_rect.y + h_rect.height,
            "hud.health {h_rect:?} must enclose live health center (75, 1251)"
        );
        assert!(
            m_rect.x <= 148
                && 148 < m_rect.x + m_rect.width
                && m_rect.y <= 1288
                && 1288 < m_rect.y + m_rect.height,
            "hud.mana {m_rect:?} must enclose live mana center (148, 1288)"
        );

        for bad in [
            r#"{ "x": 0.9, "y": 0.1, "width": 0.2, "height": 0.1 }"#,
            r#"{ "x": -0.1, "y": 0.1, "width": 0.2, "height": 0.1 }"#,
            r#"{ "x": 0.1, "y": 0.1, "width": 0.0, "height": 0.1 }"#,
        ] {
            let json =
                format!(r#"{{ "schemaVersion": 1, "gameId": "t", "hud": {{ "r": {bad} }} }}"#);
            assert!(
                parse_hud_calib_rois(&json, 1280, 720, None).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn dynamic_orb_locator_measures_fill_rejects_absent_hud_and_exports_bounded_bmp_crop() {
        let (fw, fh) = (200u32, 200u32);
        let roi = SensorRoiRect {
            x: 10,
            y: 10,
            width: 140,
            height: 140,
        };

        // 1. Blank white (like hud-after.png) and blank black frames fail closed as Unknown, never 0.0.
        let white = vec![255u8; (fw * fh * 4) as usize];
        assert_eq!(
            evaluate_orb_gauge_bgra(&white, fw, fh, roi, OrbHue::Red).unwrap_err(),
            "hud-absent-uniform-roi"
        );
        let black = vec![0u8; (fw * fh * 4) as usize];
        assert_eq!(
            evaluate_orb_gauge_bgra(&black, fw, fh, roi, OrbHue::Blue).unwrap_err(),
            "hud-absent-uniform-roi"
        );

        // 2. Non-uniform greyscale checkerboard with no orb liquid fails closed as hud-orb-not-detected.
        let mut grey_tex = vec![40u8; (fw * fh * 4) as usize];
        for y in 0..fh {
            for x in 0..fw {
                if (x + y) % 2 == 0 {
                    let i = ((y * fw + x) * 4) as usize;
                    grey_tex[i] = 180;
                    grey_tex[i + 1] = 180;
                    grey_tex[i + 2] = 180;
                    grey_tex[i + 3] = 255;
                }
            }
        }
        assert_eq!(
            evaluate_orb_gauge_bgra(&grey_tex, fw, fh, roi, OrbHue::Red).unwrap_err(),
            "hud-orb-not-detected"
        );

        // 3. Synthetic circular orbs (full 1.0 and half 0.5) with dark rim + yellow overlay digits.
        let paint_orb = |fill_frac: f64, hue: OrbHue| -> Vec<u8> {
            let mut buf = vec![240u8; (fw * fh * 4) as usize];
            let (cx, cy, rad) = (82.0_f64, 84.0_f64, 40.0_f64);
            let waterline = cy + rad - fill_frac * (2.0 * rad);
            for y in 0..fh {
                for x in 0..fw {
                    let dx = f64::from(x) - cx;
                    let dy = f64::from(y) - cy;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let i = ((y * fw + x) * 4) as usize;
                    if dist >= rad - 2.0 && dist <= rad + 2.0 {
                        // Dark circular bezel rim
                        buf[i] = 15;
                        buf[i + 1] = 15;
                        buf[i + 2] = 15;
                        buf[i + 3] = 255;
                    } else if dist < rad - 2.0 {
                        if (dy.abs() < 6.0) && (dx.abs() < 16.0) {
                            // Centered bright yellow HUD digits (must not bias fill ratio)
                            buf[i] = 10;
                            buf[i + 1] = 230;
                            buf[i + 2] = 250;
                            buf[i + 3] = 255;
                        } else if f64::from(y) >= waterline {
                            match hue {
                                OrbHue::Red => {
                                    buf[i] = 30;
                                    buf[i + 1] = 35;
                                    buf[i + 2] = 220;
                                }
                                OrbHue::Blue => {
                                    buf[i] = 225;
                                    buf[i + 1] = 60;
                                    buf[i + 2] = 45;
                                }
                                OrbHue::Green => {
                                    buf[i] = 25;
                                    buf[i + 1] = 210;
                                    buf[i + 2] = 60;
                                }
                            }
                            buf[i + 3] = 255;
                        } else {
                            // Empty dark orb upper interior
                            buf[i] = 30;
                            buf[i + 1] = 30;
                            buf[i + 2] = 30;
                            buf[i + 3] = 255;
                        }
                    }
                }
            }
            buf
        };

        let full_red = paint_orb(1.0, OrbHue::Red);
        let m_full =
            evaluate_orb_gauge_bgra(&full_red, fw, fh, roi, OrbHue::Red).expect("full red");
        assert!(m_full.ratio >= 0.92, "expected ~1.0, got {}", m_full.ratio);
        assert!((m_full.orb.center_x as i32 - 82).abs() <= 2);
        assert!((m_full.orb.center_y as i32 - 84).abs() <= 4);

        let half_blue = paint_orb(0.5, OrbHue::Blue);
        let m_half =
            evaluate_orb_gauge_bgra(&half_blue, fw, fh, roi, OrbHue::Blue).expect("half blue");
        assert!(
            (m_half.ratio - 0.5).abs() <= 0.10,
            "expected ~0.5, got {}",
            m_half.ratio
        );

        // 4. Bounded BMP crop export round-trips header & pixels and rejects traversal / bad ext.
        let tmp = tempfile::tempdir().expect("tempdir");
        let bad_ext = tmp.path().join("crop.png");
        assert!(write_bgra_crop_bmp(&full_red, fw, fh, roi, &bad_ext).is_err());
        let bad_trav = tmp.path().join("../escape.bmp");
        assert!(write_bgra_crop_bmp(&full_red, fw, fh, roi, &bad_trav).is_err());

        let bmp_path = tmp.path().join("hud_crop_w101.bmp");
        let written_rect =
            write_bgra_crop_bmp(&full_red, fw, fh, roi, &bmp_path).expect("write bmp");
        assert_eq!(written_rect, roi);
        let bytes = std::fs::read(&bmp_path).expect("read bmp");
        assert_eq!(&bytes[0..2], b"BM");
        assert_eq!(bytes.len(), 54 + (roi.width * roi.height * 4) as usize);
    }

    /// Hue-matched scenery with the HUD hidden must fail closed, not read as a gauge. Before the
    /// shape checks, orange scenery and the potion row on the live P1-REV3-GLOBES frame read
    /// 0.52-1.0 through the moved health/mana ROIs.
    #[test]
    fn dynamic_orb_locator_rejects_hue_matched_scenery() {
        let (fw, fh) = (200u32, 200u32);
        let roi = SensorRoiRect {
            x: 10,
            y: 10,
            width: 140,
            height: 140,
        };
        let set = |buf: &mut [u8], x: u32, y: u32, bgr: (u8, u8, u8)| {
            let i = ((y * fw + x) * 4) as usize;
            buf[i] = bgr.0;
            buf[i + 1] = bgr.1;
            buf[i + 2] = bgr.2;
            buf[i + 3] = 255;
        };

        // 1. Orange fire filling the whole search window, with luma variation.
        let mut fire = vec![240u8; (fw * fh * 4) as usize];
        for y in 0..fh {
            for x in 0..fw {
                let g = 110 + ((x + y) % 60) as u8;
                set(&mut fire, x, y, (40, g, 250));
            }
        }
        let err = evaluate_orb_gauge_bgra(&fire, fw, fh, roi, OrbHue::Red).unwrap_err();
        assert!(err.starts_with("hud-orb-not-detected"), "{err}");

        // 2. A small red disk sitting inside a larger red square patch: the colour runs past the
        //    disk's rim, so it is not an isolated orb (this case reaches the ring check).
        let mut patch = vec![240u8; (fw * fh * 4) as usize];
        let (cx, cy, rad) = (80.0_f64, 80.0_f64, 30.0_f64);
        for y in 0..fh {
            for x in 0..fw {
                let dist = (f64::from(x) - cx).hypot(f64::from(y) - cy);
                if dist < rad {
                    set(&mut patch, x, y, (30, 35, 220));
                } else if (35..125).contains(&x) && (35..125).contains(&y) {
                    set(
                        &mut patch,
                        x,
                        y,
                        (40, 40, if (x + y) % 2 == 0 { 200 } else { 120 }),
                    );
                }
            }
        }
        let err = evaluate_orb_gauge_bgra(&patch, fw, fh, roi, OrbHue::Red).unwrap_err();
        assert!(err.starts_with("hud-orb-not-detected"), "{err}");
    }

    #[test]
    fn parses_hud_calib_json_into_pixel_rois() {
        let json = r#"{
            "schemaVersion": 1,
            "gameId": "minecraft",
            "hud": {
                "hearts": { "anchor": "bottom-center", "dx": -91, "dy": -39, "dw": 81, "dh": 9, "scaleMode": "minecraft-gui" },
                "crosshair": { "anchor": "center", "dx": -8, "dy": -8, "dw": 16, "dh": 16, "scaleMode": "minecraft-gui" }
            }
        }"#;
        let rois = parse_hud_calib_rois(json, 1920, 1080, None).unwrap();
        assert_eq!(rois.len(), 2);
        assert_eq!(rois["hud.hearts"].width, 324);
        assert_eq!(
            rois["hud.crosshair"],
            SensorRoiRect {
                x: 928,
                y: 508,
                width: 64,
                height: 64,
            }
        );
    }

    #[test]
    fn rejects_unknown_anchor_scale_and_zero_frame() {
        let mut bad_anchor = minecraft_spec();
        bad_anchor.anchor = "nowhere".into();
        assert!(resolve_hud_roi(&bad_anchor, 1920, 1080, None).is_err());
        let mut bad_scale = minecraft_spec();
        bad_scale.scale_mode = "magic".into();
        assert!(resolve_hud_roi(&bad_scale, 1920, 1080, None).is_err());
        assert!(resolve_hud_roi(&minecraft_spec(), 0, 1080, None).is_err());
    }

    #[test]
    fn foveated_supervisor_caches_dormant_rois_matches_templates_and_trips_allostasis_gate() {
        let manifest = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "provides_data": {
                    "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hud.hearts", "orientation": "horizontal" },
                    "hud.chest_icon": { "kind": "template_match", "template_id": "chest", "min_confidence": 0.85 }
                }
            }"#,
        )
        .unwrap();

        let (w, h) = (32u32, 32u32);
        let mut frame = vec![20u8; (w * h * 4) as usize];
        // Paint bright red health bar across top-left 16x4 ROI (full = 1.0).
        for y in 0..4 {
            for x in 0..16 {
                let idx = ((y * w + x) * 4) as usize;
                frame[idx] = 10;
                frame[idx + 1] = 10;
                frame[idx + 2] = 240;
                frame[idx + 3] = 255;
            }
        }
        // Paint 8x8 half-split icon template at (16, 16) (non-zero variance at stride 1 & 2).
        let mut tpl = vec![0u8; 8 * 8 * 4];
        for ty in 0..8u32 {
            for tx in 0..8u32 {
                let bright = if tx < 4 { 230u8 } else { 30u8 };
                let tidx = ((ty * 8 + tx) * 4) as usize;
                tpl[tidx] = bright;
                tpl[tidx + 1] = bright;
                tpl[tidx + 2] = bright;
                tpl[tidx + 3] = 255;
                let fidx = (((16 + ty) * w + (16 + tx)) * 4) as usize;
                frame[fidx] = bright;
                frame[fidx + 1] = bright;
                frame[fidx + 2] = bright;
                frame[fidx + 3] = 255;
            }
        }

        let mut rois = BTreeMap::new();
        rois.insert(
            "hud.hearts".to_string(),
            SensorRoiRect {
                x: 0,
                y: 0,
                width: 16,
                height: 4,
            },
        );

        let mut sup = FoveatedSensorSupervisor::default();
        sup.register_template("chest", 8, 8, tpl).unwrap();

        // Tick 1 (t=100ms): cold start -> reads both sensors, full health (1.0), template matched.
        let r1 = sup.evaluate_tick(&manifest, &rois, &frame, w, h, 100);
        assert_eq!(r1.roi_reads, 2);
        assert_eq!(
            r1.readings["vital.health_ratio"],
            SensorFactValue::Ratio(1.0)
        );
        assert!(matches!(
            r1.readings["hud.chest_icon"],
            SensorFactValue::Matched { matched: true, .. }
        ));
        assert_eq!(r1.hysteresis_gates["vital.health_ratio"], false);

        // Ticks 2..=4 (static frame) -> after 3 static frames, all sectors sleep and cache is reused!
        let _ = sup.evaluate_tick(&manifest, &rois, &frame, w, h, 116);
        let _ = sup.evaluate_tick(&manifest, &rois, &frame, w, h, 132);
        let r4 = sup.evaluate_tick(&manifest, &rois, &frame, w, h, 148);
        assert_eq!(r4.active_sectors, 0);
        assert_eq!(r4.savings_permille, 1000);
        assert_eq!(r4.roi_reads, 0);
        assert_eq!(r4.cached_reused, 2);

        // Tick 5 (t=248ms): sudden drop to 0.0 health in top-left ROI wakes ONLY that ROI and trips allostasis!
        for y in 0..4 {
            for x in 0..16 {
                let idx = ((y * w + x) * 4) as usize;
                frame[idx] = 20;
                frame[idx + 1] = 20;
                frame[idx + 2] = 20;
            }
        }
        let r5 = sup.evaluate_tick(&manifest, &rois, &frame, w, h, 248);
        assert!(r5.active_sectors > 0 && r5.active_sectors < 256);
        assert_eq!(
            r5.readings["vital.health_ratio"],
            SensorFactValue::Ratio(0.0)
        );
        assert_eq!(r5.hysteresis_gates["vital.health_ratio"], true);
    }

    #[test]
    fn synthetic_perturbation_suite_covers_hdr_tonemap_mc_scale_and_texture_density() {
        // 1. HDR scRGB FP16 -> BGRA8 tonemapped bar gauge evaluation preserves half-filled bar.
        let mut fp16_frame = vec![0u8; 32 * 4 * 8];
        for y in 0..4usize {
            for x in 0..16usize {
                let idx = (y * 32 + x) * 8;
                // 1.0f in IEEE-754 half precision = 0x3C00 (bright green channel).
                fp16_frame[idx + 2..idx + 4].copy_from_slice(&0x3C00u16.to_le_bytes());
                fp16_frame[idx + 6..idx + 8].copy_from_slice(&0x3C00u16.to_le_bytes());
            }
        }
        let bgra =
            crate::win_edge_guards::tonemap_fp16_scrgb_to_bgra8(&fp16_frame).expect("tonemap fp16");
        let roi = SensorRoiRect {
            x: 0,
            y: 0,
            width: 32,
            height: 4,
        };
        let ratio = evaluate_bar_gauge_bgra(&bgra, 32, 4, roi).expect("bar gauge");
        assert!((ratio - 0.5).abs() < 0.02, "expected ~0.5, got {ratio}");

        // 2. Low-texture flat frame vs checkerboard high-texture edge density discrimination.
        let flat = vec![64u8; 32 * 8 * 4];
        let mut textured = vec![32u8; 32 * 8 * 4];
        for y in 0..8usize {
            for x in 0..32usize {
                if (x + y) % 2 == 0 {
                    let i = (y * 32 + x) * 4;
                    textured[i] = 220;
                    textured[i + 1] = 220;
                    textured[i + 2] = 220;
                }
            }
        }
        let r_box = SensorRoiRect {
            x: 0,
            y: 0,
            width: 32,
            height: 8,
        };
        let d_flat = compute_roi_luma_edge_density_bgra(&flat, 32, 8, r_box).expect("flat");
        let d_tex = compute_roi_luma_edge_density_bgra(&textured, 32, 8, r_box).expect("textured");
        assert!(d_flat < 0.01 && d_tex > 0.8);
    }

    #[test]
    fn empty_ocr_region_reports_unknown_instead_of_empty_text() {
        let manifest = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "ocr-test",
                "pack_revision": "0.1.0",
                "provides_data": {
                    "ui.prompt_text": { "kind": "ocr_region", "roi_key": "hud.prompt" }
                }
            }"#,
        )
        .expect("manifest");
        let mut rois = BTreeMap::new();
        rois.insert(
            "hud.prompt".to_string(),
            SensorRoiRect {
                x: 0,
                y: 0,
                width: 64,
                height: 32,
            },
        );
        let blank = vec![255u8; 64 * 32 * 4];
        let readings = evaluate_manifest_sensors(&manifest, &rois, &blank, 64, 32);
        match readings.get("ui.prompt_text") {
            Some(SensorFactValue::Unknown(reason)) => {
                #[cfg(windows)]
                assert_eq!(reason, "ocr-empty-text");
                #[cfg(not(windows))]
                assert!(!reason.is_empty());
            }
            other => panic!("blank OCR frame must report Unknown, got {other:?}"),
        }
    }
}
