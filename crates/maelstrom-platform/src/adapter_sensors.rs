//! `adapter_sensors`: Game-neutral BGRA8 sensor evaluators for `AdapterManifest`
//! (`BarGauge` chroma/luma fill ratio + `OcrRegion` WinRT OCR, `PROP-FACTS-01`).

use std::collections::BTreeMap;

use maelstrom_core::adapter_manifest::{AdapterManifest, SensorBinding};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorRoiRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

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
    if roi.width == 0 || roi.height == 0 || roi.x + roi.width > frame_w || roi.y + roi.height > frame_h {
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
    if roi.width == 0 || roi.height == 0 || roi.x + roi.width > frame_w || roi.y + roi.height > frame_h {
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
}
