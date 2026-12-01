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

use std::collections::BTreeMap;

use maelstrom_core::adapter_manifest::{AdapterManifest, SensorBinding};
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
    Unknown(String),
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
            let b = bgra[idx] as f64;
            let g = bgra[idx + 1] as f64;
            let r = bgra[idx + 2] as f64;
            // Rec.601 luma weights are the standard brightness projection. The
            // 64 luma / 28 chroma cutoffs are heuristic defaults that reject dark
            // background and near-gray pixels; they are not a qualified detector
            // and must be tuned against replay fixtures before a fact is promoted.
            let luma = 0.299 * r + 0.587 * g + 0.114 * b;
            let chroma = r.max(g).max(b) - r.min(g).min(b);
            if luma > 64.0 && chroma > 28.0 {
                active += 1;
            }
        }
    }
    Ok(active as f64 / total as f64)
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

/// Evaluates all `BarGauge` and `OcrRegion` sensors declared in `manifest.provides_data`.
pub fn evaluate_manifest_sensors(
    manifest: &AdapterManifest,
    rois: &BTreeMap<String, SensorRoiRect>,
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
) -> BTreeMap<String, SensorFactValue> {
    let mut out = BTreeMap::new();
    for (fact_id, sensor) in &manifest.provides_data {
        let val = match sensor {
            SensorBinding::BarGauge { roi_key, .. } => match rois.get(roi_key) {
                Some(&roi) => match evaluate_bar_gauge_bgra(bgra, frame_w, frame_h, roi) {
                    Ok(ratio) => SensorFactValue::Ratio(ratio),
                    Err(e) => SensorFactValue::Unknown(e),
                },
                None => SensorFactValue::Unknown(format!("missing-roi:{roi_key}")),
            },
            SensorBinding::OcrRegion { roi_key, .. } => match rois.get(roi_key) {
                Some(&roi) => match evaluate_ocr_region_bgra(bgra, frame_w, frame_h, roi) {
                    Ok(txt) => SensorFactValue::Text(txt),
                    Err(e) => SensorFactValue::Unknown(e),
                },
                None => SensorFactValue::Unknown(format!("missing-roi:{roi_key}")),
            },
            _ => SensorFactValue::Unknown("unsupported-sensor-kind".into()),
        };
        out.insert(fact_id.clone(), val);
    }
    out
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
#[serde(rename_all = "camelCase")]
struct HudCalibEntry {
    anchor: String,
    dx: f64,
    dy: f64,
    dw: f64,
    dh: f64,
    #[serde(default)]
    scale_mode: String,
    #[serde(default = "default_reference_width")]
    reference_width: u32,
    #[serde(default = "default_reference_height")]
    reference_height: u32,
    #[serde(default)]
    ui_scale: Option<u32>,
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
        let spec = HudRoiSpec {
            anchor: entry.anchor,
            dx: entry.dx,
            dy: entry.dy,
            dw: entry.dw,
            dh: entry.dh,
            scale_mode: if entry.scale_mode.is_empty() {
                "proportional".to_string()
            } else {
                entry.scale_mode
            },
            reference_width: entry.reference_width,
            reference_height: entry.reference_height,
            ui_scale: entry.ui_scale,
        };
        let roi = resolve_hud_roi(&spec, frame_w, frame_h, explicit_ui_scale)
            .map_err(|e| format!("ROI '{key}': {e}"))?;
        out.insert(format!("hud.{key}"), roi);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
