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
                SensorBinding::BarGauge { roi_key, .. } => match rois.get(roi_key) {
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
                            match evaluate_bar_gauge_bgra(bgra, frame_w, frame_h, roi) {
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

    /// Normalized `{x, y, width, height}` entries (0f7d0547, used by `games/w101/hud-calib.json`)
    /// scale with the frame, and coordinates outside `[0, 1]` are rejected.
    #[test]
    fn parses_normalized_hud_calib_entries_and_rejects_out_of_range() {
        let w101 = include_str!("../../../games/w101/hud-calib.json");
        for (w, h) in [(1280u32, 720u32), (1920, 1080)] {
            let rois = parse_hud_calib_rois(w101, w, h, None).expect("w101 hud-calib");
            let health = rois["hud.health"];
            // health is { x: 0.015, y: 0.80, width: 0.055, height: 0.14 }
            // Edges round outward by under a pixel each, so check edges, not sizes.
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
}
