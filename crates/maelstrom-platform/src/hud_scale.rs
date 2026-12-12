//! HUD scale detection: finds which GUI scale the game is actually drawing its HUD at by trying
//! each candidate scale's hotbar ROI and keeping the one where a 9-slot row is visible.
//!
//! Why: `parse_hud_calib_rois` derives the scale from the window size, and on 2026-12-07 it chose
//! Minecraft GUI scale 4 at 2560x1380 while the game drew at 3. Every HUD ROI then missed: the
//! hotbar score was 0.999 (no evidence), so the phase gate voided valid in-world vitals. Swept on
//! the same frame (`logs/menu_hops/inworld_8.bgra`), only scale 3 scored above the gate (6.07;
//! scales 1-2 and 4-6 stayed at or below 1.23). Measuring beats assuming.
//!
//! Fails closed: no candidate at or above [`GAMEPLAY_SLOT_ROW_MIN_SCORE`] returns `None`, and two
//! candidates within [`MIN_WINNER_RATIO`] of each other return `None` (ambiguous), so a caller
//! never gets a guessed scale. Observe-only; it reads a frame the caller already captured.

use std::collections::BTreeMap;

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

use crate::adapter_sensors::{
    parse_hud_calib_rois, slot_row_evidence_bgra, SensorRoiRect, GAMEPLAY_SLOT_ROW_MIN_SCORE,
};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.hud-scale",
        inputs: &["bgra-frame", "hud-calib"],
        outputs: &["hud-scale", "hud-rois"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Hotbar ROI key the detection scores (same convention as the phase gate's evidence table).
pub const HOTBAR_ROI: &str = "hud.hotbar";
/// Minecraft's GUI scale setting runs 1..=6 on large displays; other packs pass their own range.
pub const DEFAULT_SCALES: std::ops::RangeInclusive<u32> = 1..=6;
/// The winner must beat the runner-up by this factor. On the live frame the margin was about
/// 4.9x (6.07 vs 1.23); 1.5x leaves room for noise while still refusing two plausible scales.
pub const MIN_WINNER_RATIO: f64 = 1.5;

/// The detected scale, its evidence score and the ROIs resolved at that scale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HudScaleDetection {
    /// GUI scale the HUD is drawn at.
    pub ui_scale: u32,
    /// Hotbar slot-row score at that scale.
    pub score: f64,
    /// Every candidate's score, for traces: `(scale, score)`.
    pub candidates: Vec<(u32, f64)>,
    /// All pack ROIs resolved at `ui_scale`.
    pub rois: BTreeMap<String, SensorRoiRect>,
}

/// Tries each scale in `scales` and returns the one whose hotbar shows a 9-slot row, or `None`
/// when no scale does or the best is not clearly ahead. `Err` only for a bad calib document or
/// frame. Scales whose ROIs fall outside the frame are skipped.
pub fn detect_hud_scale(
    calib_json: &str,
    bgra: &[u8],
    width: u32,
    height: u32,
    scales: std::ops::RangeInclusive<u32>,
) -> Result<Option<HudScaleDetection>, String> {
    let expected = (width as usize) * (height as usize) * 4;
    if bgra.len() != expected {
        return Err(format!("bgra len {} != expected {expected}", bgra.len()));
    }
    let mut candidates = Vec::new();
    let mut best: Option<(u32, f64, BTreeMap<String, SensorRoiRect>)> = None;
    for scale in scales {
        let Ok(rois) = parse_hud_calib_rois(calib_json, width, height, Some(scale)) else {
            continue;
        };
        let Some(roi) = rois.get(HOTBAR_ROI).copied() else {
            return Err(format!("hud-calib has no {HOTBAR_ROI} ROI"));
        };
        let Ok(evidence) = slot_row_evidence_bgra(bgra, width, height, roi, 9) else {
            continue;
        };
        candidates.push((scale, evidence.score));
        if best.as_ref().is_none_or(|b| evidence.score > b.1) {
            best = Some((scale, evidence.score, rois));
        }
    }
    let Some((ui_scale, score, rois)) = best else {
        return Ok(None);
    };
    let runner_up = candidates
        .iter()
        .filter(|(s, _)| *s != ui_scale)
        .map(|(_, v)| *v)
        .fold(0.0, f64::max);
    if score < GAMEPLAY_SLOT_ROW_MIN_SCORE || score < runner_up * MIN_WINNER_RATIO {
        return Ok(None);
    }
    Ok(Some(HudScaleDetection {
        ui_scale,
        score,
        candidates,
        rois,
    }))
}

/// Resolves a pack's HUD ROIs for one frame, measuring the GUI scale when it can.
///
/// An explicit scale wins. Packs without a [`HOTBAR_ROI`] (nothing to measure) get the
/// size-derived ROIs unchanged. Otherwise the detected scale's ROIs are used, and when nothing is
/// detected the size-derived ROIs are kept: the phase gate then finds no gameplay evidence on
/// them and voids phase-bound facts, so the fallback never makes a guessed fact valid.
pub fn resolve_hud_rois(
    calib_json: &str,
    bgra: &[u8],
    width: u32,
    height: u32,
    explicit_ui_scale: Option<u32>,
) -> Result<(BTreeMap<String, SensorRoiRect>, Option<HudScaleDetection>), String> {
    if explicit_ui_scale.is_some() {
        return Ok((
            parse_hud_calib_rois(calib_json, width, height, explicit_ui_scale)?,
            None,
        ));
    }
    let base = parse_hud_calib_rois(calib_json, width, height, None)?;
    if !base.contains_key(HOTBAR_ROI) {
        return Ok((base, None));
    }
    match detect_hud_scale(calib_json, bgra, width, height, DEFAULT_SCALES)? {
        Some(d) => Ok((d.rois.clone(), Some(d))),
        None => Ok((base, None)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const CALIB: &str = include_str!("../../../games/minecraft/hud-calib.json");
    pub(crate) const W: u32 = 1280;
    pub(crate) const H: u32 = 720;

    /// Textured background (every pixel differs from its neighbor by a pseudo-random step).
    pub(crate) fn background() -> Vec<u8> {
        let mut f = vec![0u8; (W * H * 4) as usize];
        let mut s = 0x2545_f491u32;
        for px in f.as_chunks_mut::<4>().0 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let v = (s % 160) as u8 + 40;
            px.copy_from_slice(&[v, v, v, 255]);
        }
        f
    }

    /// Draws a 9-slot hotbar into `roi`: flat gray cells with dark 2 px borders.
    pub(crate) fn draw_hotbar(f: &mut [u8], roi: SensorRoiRect) {
        for y in roi.y..roi.y + roi.height {
            for x in roi.x..roi.x + roi.width {
                let local = (x - roi.x) * 9 % roi.width;
                let border = local < 2 * 9 || local >= roi.width - 2 * 9;
                let v = if border { 20 } else { 140 };
                let i = ((y * W + x) * 4) as usize;
                f[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
    }

    #[test]
    fn the_scale_the_hotbar_is_drawn_at_wins() {
        let roi3 = parse_hud_calib_rois(CALIB, W, H, Some(3)).unwrap()[HOTBAR_ROI];
        let mut f = background();
        draw_hotbar(&mut f, roi3);
        let d = detect_hud_scale(CALIB, &f, W, H, DEFAULT_SCALES)
            .unwrap()
            .expect("scale detected");
        assert_eq!(d.ui_scale, 3, "{:?}", d.candidates);
        assert!(d.score >= GAMEPLAY_SLOT_ROW_MIN_SCORE);
        assert_eq!(d.rois[HOTBAR_ROI], roi3);
    }

    #[test]
    fn resolve_uses_the_measured_scale_and_falls_back_without_evidence() {
        let roi3 = parse_hud_calib_rois(CALIB, W, H, Some(3)).unwrap()[HOTBAR_ROI];
        let mut f = background();
        draw_hotbar(&mut f, roi3);
        let (rois, d) = resolve_hud_rois(CALIB, &f, W, H, None).unwrap();
        assert_eq!(rois[HOTBAR_ROI], roi3);
        assert_eq!(d.map(|d| d.ui_scale), Some(3));
        // Explicit scale wins even when the frame says otherwise.
        let (rois, d) = resolve_hud_rois(CALIB, &f, W, H, Some(2)).unwrap();
        assert_eq!(rois, parse_hud_calib_rois(CALIB, W, H, Some(2)).unwrap());
        assert!(d.is_none());
        // No hotbar: the size-derived ROIs, no detection.
        let blank = background();
        let (rois, d) = resolve_hud_rois(CALIB, &blank, W, H, None).unwrap();
        assert_eq!(rois, parse_hud_calib_rois(CALIB, W, H, None).unwrap());
        assert!(d.is_none());
        // A pack with no hotbar ROI is passed through untouched.
        let w101 = include_str!("../../../games/w101/hud-calib.json");
        let (rois, d) = resolve_hud_rois(w101, &blank, W, H, None).unwrap();
        assert_eq!(rois, parse_hud_calib_rois(w101, W, H, None).unwrap());
        assert!(d.is_none());
    }

    #[test]
    fn no_hotbar_means_no_scale() {
        let f = background();
        assert_eq!(
            detect_hud_scale(CALIB, &f, W, H, DEFAULT_SCALES).unwrap(),
            None
        );
        assert!(detect_hud_scale(CALIB, &f[4..], W, H, DEFAULT_SCALES).is_err());
    }
}
