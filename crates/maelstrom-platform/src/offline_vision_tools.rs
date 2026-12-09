//! Offline commands over saved frames and recorded plans: a grid-level frame diff, HUD scale
//! detection, positioned OCR lines and a GOAP plan preview. The diff and the plan answer through the data service's registry, so withdrawing the provider refuses
//! the command. They read bounded files or typed JSON, send no input and open no client; a plan
//! is a preview to compare with the engine's real routine, never something to execute.

use std::collections::BTreeMap;
use std::io::Read;

use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_core::goap::{GoapAction, GoapPlanner, GoapQuery, PlanGoap, WorldState};
use maelstrom_core::multi_radix_frame::{DiffGrids, GridDiffQuery, GridDiffer, GridRoiRect};
use serde::Deserialize;
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.inspect.vision-tools",
        inputs: &["command-line", "saved-frames", "plan-json"],
        outputs: &["vision-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[
        "core.vision.grid-diff",
        "core.planning.goap",
        "platform.vision.hud-scale",
        "platform.vision.ocr-words",
        "platform.vision.position-hud",
        "platform.learn.human-pace",
        "platform.control.nav-controller",
    ],
};

/// Largest frame file read; an 8K BGRA frame is about 133 MB.
const MAX_FRAME_BYTES: u64 = 140_000_000;
/// Largest plan JSON accepted from the command line.
const MAX_PLAN_BYTES: usize = 64 * 1024;
/// Most actions a preview accepts; the planner's own search budget bounds the rest.
const MAX_ACTIONS: usize = 256;
/// Default per-cell luma change counted as changed on a 0..=255 grid: a starting value, not a
/// measured threshold; override with `--threshold`.
const DEFAULT_CELL_DELTA: u16 = 16;

/// Runs `--grid-diff`, `--hud-scale`, `--ocr-lines`, `--position-hud`, `--human-pace`,
/// `--learn-position-font`, `--learn-row-font`, `--position-plausibility`, `--nav-replay` or
/// `--plan-preview`, or returns `None`
/// when none is asked for.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    if let Some(before) = flag("--grid-diff") {
        Some(grid_diff(
            registry,
            before,
            flag("--after"),
            flag("--width"),
            flag("--height"),
            flag("--roi"),
            flag("--threshold"),
        ))
    } else if let Some(frame) = flag("--hud-scale") {
        Some(hud_scale(
            frame,
            flag("--calib"),
            flag("--width"),
            flag("--height"),
        ))
    } else if let Some(frame) = flag("--ocr-lines") {
        Some(ocr_lines(frame, flag("--width"), flag("--height")))
    } else if let Some(frame) = flag("--position-hud") {
        Some(position_hud(
            frame,
            flag("--width"),
            flag("--height"),
            flag("--font"),
        ))
    } else if let Some(path) = flag("--human-pace") {
        Some(read_text(path).map(|t| json!(crate::human_pace::human_pace_from_jsonl(&t))))
    } else if let Some(path) = flag("--learn-position-font") {
        Some(learn_position_font(
            path,
            flag("--crops"),
            flag("--crop-size"),
            flag("--full-width"),
            flag("--out"),
        ))
    } else if let Some(path) = flag("--learn-row-font") {
        Some(learn_row_font(
            path,
            flag("--width"),
            flag("--height"),
            flag("--out"),
        ))
    } else if let Some(path) = flag("--position-plausibility") {
        Some(read_text(path).and_then(|t| position_plausibility(&t)))
    } else if let Some(path) = flag("--nav-replay") {
        Some(read_text(path).map(|t| nav_replay(&t)))
    } else {
        flag("--plan-preview").map(|json| plan_preview(registry, json))
    }
}

/// `--hud-scale <bgra> --calib <hud-calib.json> --width W --height H`: which GUI scale the saved
/// frame's HUD is drawn at, or `null` when no scale shows a hotbar (see `hud_scale`).
fn hud_scale(
    frame: &str,
    calib: Option<&str>,
    width: Option<&str>,
    height: Option<&str>,
) -> Result<Value, String> {
    let calib = calib.ok_or("missing --calib <hud-calib.json>")?;
    let text = std::fs::read_to_string(calib).map_err(|e| format!("read '{calib}': {e}"))?;
    if text.len() > MAX_PLAN_BYTES {
        return Err(format!("'{calib}' exceeds {MAX_PLAN_BYTES} bytes"));
    }
    let detected = crate::hud_scale::detect_hud_scale(
        &text,
        &read_frame(frame)?,
        number(width, "--width")?,
        number(height, "--height")?,
        crate::hud_scale::DEFAULT_SCALES,
    )?;
    Ok(json!({ "detection": detected }))
}

/// `--ocr-lines <bgra> --width W --height H`: OCR lines with word boxes, tiled for small text.
fn ocr_lines(frame: &str, width: Option<&str>, height: Option<&str>) -> Result<Value, String> {
    let lines = crate::ocr_words::recognize_lines_tiled(
        &read_frame(frame)?,
        number(width, "--width")?,
        number(height, "--height")?,
    )?;
    Ok(json!({ "lines": lines }))
}

/// `--position-hud <bgra> --width W --height H [--font position-font.json]`: the game's
/// on-screen coordinates, or `null`. With `--font` (a font from `--learn-position-font`, e.g.
/// `games/minecraft/position-font.json`) the learned font reads it and a failed read reports
/// its transcription; without it, WinRT OCR does.
fn position_hud(
    frame: &str,
    width: Option<&str>,
    height: Option<&str>,
    font: Option<&str>,
) -> Result<Value, String> {
    use crate::position_hud::{position_ocr_crop, read_position_bgra, PositionFont};
    let (bgra, w, h) = (
        read_frame(frame)?,
        number(width, "--width")?,
        number(height, "--height")?,
    );
    let Some(font_path) = font else {
        return Ok(json!({ "xyz": read_position_bgra(&bgra, w, h), "reader": "winrt" }));
    };
    let font: PositionFont = serde_json::from_str(&read_text(font_path)?)
        .map_err(|e| format!("parse '{font_path}': {e}"))?;
    let (crop, cw, ch) = position_ocr_crop(&bgra, w, h).ok_or("frame size does not match")?;
    let xyz = font.read_ink(&crop, cw, ch);
    let lines = if xyz.is_none() {
        font.transcribe_ink(&crop, cw, ch)
    } else {
        Vec::new()
    };
    Ok(json!({ "xyz": xyz, "reader": "font", "lines": lines }))
}

/// `--learn-position-font <frames.jsonl> --crops <raw> --crop-size WxH --full-width W
/// [--out font.json]`: learns the coordinate font from a recording.
///
/// `frames.jsonl` is the teach recorder's frame log; every line with an `xyz` label is a
/// training example. `--crops` holds every video frame's top-left HUD corner as raw BGRA, one
/// `WxH` crop per frame in video order (ffmpeg `crop`), indexed by `video_frame`.
/// Even-numbered examples train, odd-numbered ones are a holdout: the report gives holdout
/// accuracy against the labels, so a font is only trusted when it reads unseen frames right.
fn learn_position_font(
    frames_log: &str,
    crops: Option<&str>,
    crop_size: Option<&str>,
    full_width: Option<&str>,
    out: Option<&str>,
) -> Result<Value, String> {
    use crate::position_hud::{ink_crop, position_label, PositionFont};
    let (cw, ch) = crop_size
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
        .ok_or("missing --crop-size WxH")?;
    let full_width: u32 = number(full_width, "--full-width")?;
    let crops_path = crops.ok_or("missing --crops <raw>")?;
    let raw = std::fs::read(crops_path).map_err(|e| format!("read '{crops_path}': {e}"))?;
    let mut labelled: BTreeMap<u64, [i32; 3]> = BTreeMap::new();
    for line in read_text(frames_log)?.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let (Some(n), Some(a)) = (v["video_frame"].as_u64(), v["xyz"].as_array()) else {
            continue;
        };
        let xyz: Vec<i32> = a
            .iter()
            .filter_map(|x| x.as_i64())
            .map(|x| x as i32)
            .collect();
        if let Ok(xyz) = <[i32; 3]>::try_from(xyz) {
            labelled.insert(n, xyz);
        }
    }
    let frame_bytes = (cw * ch * 4) as usize;
    let total = raw.len() / frame_bytes.max(1);
    if raw.len() % frame_bytes.max(1) != 0 {
        return Err(format!("--crops is not a whole number of {cw}x{ch} frames"));
    }
    // Labels whose frame is missing from the crops (a shorter extract) are dropped.
    labelled.retain(|n, _| (*n as usize) < total);
    let inks: Vec<Option<(Vec<u8>, u32, u32)>> = labelled
        .keys()
        .map(|n| {
            let at = *n as usize * frame_bytes;
            ink_crop(&raw[at..at + frame_bytes], cw, ch, cw, ch, full_width)
        })
        .collect();
    let mut font = PositionFont::default();
    let (mut learned, mut rejected, mut rejects) = (0u32, 0u32, Vec::new());
    for (i, (n, xyz)) in labelled.iter().enumerate().filter(|(i, _)| i % 2 == 0) {
        let label = position_label(*xyz);
        match &inks[i] {
            Some((ink, w, h)) if font.learn_ink(ink, *w, *h, &label) => learned += 1,
            other => {
                rejected += 1;
                if rejects.len() < 8 {
                    // Glyph counts per text line, against the label's non-space length.
                    let lines: Vec<usize> = other
                        .as_ref()
                        .map(|(ink, w, h)| {
                            crate::position_hud::segment_lines(ink, *w, *h)
                                .iter()
                                .map(Vec::len)
                                .collect()
                        })
                        .unwrap_or_default();
                    let want = label.chars().filter(|c| !c.is_whitespace()).count();
                    rejects.push(
                        json!({ "video_frame": n, "label": label, "want": want, "lines": lines }),
                    );
                }
            }
        }
    }
    let (mut right, mut wrong, mut unread, mut misses) = (0u32, 0u32, 0u32, Vec::new());
    let mut unread_samples = Vec::new();
    for (i, (n, xyz)) in labelled.iter().enumerate().filter(|(i, _)| i % 2 == 1) {
        match inks[i]
            .as_ref()
            .and_then(|(ink, w, h)| font.read_ink(ink, *w, *h))
        {
            Some(r) if r == *xyz => right += 1,
            Some(r) => {
                wrong += 1;
                if misses.len() < 10 {
                    misses.push(json!({ "video_frame": n, "label": xyz, "read": r }));
                }
            }
            None => {
                unread += 1;
                // Spread over the recording, not only its first frames.
                let sample = unread_samples.len() < 8 && unread % 12 == 1;
                if let (true, Some((ink, w, h))) = (sample, inks[i].as_ref()) {
                    let lines = font.transcribe_ink(ink, *w, *h);
                    unread_samples.push(json!({ "video_frame": n, "label": xyz, "lines": lines }));
                }
            }
        }
    }
    if let Some(out) = out {
        let body = serde_json::to_string_pretty(&font).map_err(|e| e.to_string())?;
        std::fs::write(out, body).map_err(|e| format!("write '{out}': {e}"))?;
    }
    Ok(json!({
        "train": { "learned": learned, "rejected_count_mismatch": rejected, "rejects": rejects },
        "characters": font.glyphs.iter().map(|(c, (_, n))| (c.to_string(), *n)).collect::<BTreeMap<_, _>>(),
        "holdout": { "right": right, "wrong": wrong, "unread": unread, "misses": misses, "unread_samples": unread_samples },
    }))
}

/// Recording logs (teach recorder `inputs.jsonl`/`frames.jsonl`) are bounded at 64 MiB.
const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;

/// Reads a bounded UTF-8 log file.
fn read_text(path: &str) -> Result<String, String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(|e| format!("open '{path}': {e}"))?
        .take(MAX_LOG_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("read '{path}': {e}"))?;
    if text.len() as u64 > MAX_LOG_BYTES {
        return Err(format!("'{path}' exceeds {MAX_LOG_BYTES} bytes"));
    }
    Ok(text)
}

/// `--nav-replay <frames.jsonl>`: replays a recording's position track through the navigation
/// controller's hazard check and reports every fall (a drop of more than one block between
/// readings)
/// and the horizontal distance covered. A reading that moved further than the player can in the
/// time since the last accepted reading is a misread and is skipped. The allowance grows with
/// the gap, because labelled readings are sparse (621 of 4555 frames in the owner's recording)
/// and a fixed 8-block limit threw away real movement after long gaps.
fn nav_replay(text: &str) -> Value {
    /// Rounding slack (blocks) on top of the speed allowance: the HUD shows whole blocks.
    const SLACK_BLOCKS: f64 = 2.0;
    /// Horizontal blocks per second, above sprint-jumping (about 7).
    const MAX_XZ_SPEED: f64 = 10.0;
    /// Vertical blocks per second: falling reaches about 78.
    const MAX_Y_SPEED: f64 = 80.0;
    use crate::nav_controller::{hazard, NavObs};
    let mut prev: Option<NavObs> = None;
    let (mut falls, mut readings, mut skipped, mut travelled) = (Vec::new(), 0u32, 0u32, 0f64);
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(xyz) = v["xyz"].as_array().and_then(|a| {
            let n: Vec<i32> = a
                .iter()
                .filter_map(|x| x.as_i64())
                .map(|x| x as i32)
                .collect();
            <[i32; 3]>::try_from(n).ok()
        }) else {
            continue;
        };
        let obs = NavObs {
            t_ms: v["t_ms"].as_u64().unwrap_or(0),
            gameplay: true,
            xyz: Some(xyz),
            health: None,
        };
        readings += 1;
        if let Some(p) = prev {
            let [px, py, pz] = p.xyz.unwrap_or(xyz);
            let dt_s = obs.t_ms.saturating_sub(p.t_ms) as f64 / 1000.0;
            let xz = f64::from((xyz[0] - px).abs().max((xyz[2] - pz).abs()));
            let y = f64::from((xyz[1] - py).abs());
            if xz > SLACK_BLOCKS + dt_s * MAX_XZ_SPEED || y > SLACK_BLOCKS + dt_s * MAX_Y_SPEED {
                skipped += 1;
                continue;
            }
            travelled += f64::from(xyz[0] - px).hypot(f64::from(xyz[2] - pz));
            if let Some(why) = hazard(&p, &obs) {
                falls.push(
                    json!({ "t_ms": obs.t_ms, "from": p.xyz, "to": xyz, "why": why,
                    "frame": v["video_frame"] }),
                );
            }
        }
        prev = Some(obs);
    }
    json!({ "readings": readings, "skipped_ocr_jumps": skipped,
        "horizontal_blocks": travelled, "falls": falls })
}

fn read_frame(path: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| format!("open '{path}': {e}"))?
        .take(MAX_FRAME_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read '{path}': {e}"))?;
    if bytes.len() as u64 > MAX_FRAME_BYTES {
        return Err(format!("'{path}' exceeds {MAX_FRAME_BYTES} bytes"));
    }
    Ok(bytes)
}

fn number<T: std::str::FromStr>(value: Option<&str>, name: &str) -> Result<T, String> {
    value
        .ok_or_else(|| format!("missing {name}"))?
        .parse()
        .map_err(|_| format!("{name} is not a number"))
}

fn grid_diff(
    registry: &MasterRegistry,
    before: &str,
    after: Option<&str>,
    width: Option<&str>,
    height: Option<&str>,
    roi: Option<&str>,
    threshold: Option<&str>,
) -> Result<Value, String> {
    let roi = match roi {
        None => GridRoiRect {
            x0: 0,
            y0: 0,
            x1: 64,
            y1: 64,
        },
        Some(text) => {
            let parts: Vec<u8> = text
                .split(',')
                .map(|p| {
                    p.trim()
                        .parse::<u8>()
                        .map_err(|_| "--roi is x0,y0,x1,y1 in 0..=64".to_string())
                })
                .collect::<Result<_, _>>()?;
            let [x0, y0, x1, y1] = parts[..] else {
                return Err("--roi is x0,y0,x1,y1 in 0..=64".into());
            };
            GridRoiRect { x0, y0, x1, y1 }
        }
    };
    let threshold = match threshold {
        None => DEFAULT_CELL_DELTA,
        Some(t) => number(Some(t), "--threshold")?,
    };
    let (before_bytes, after_bytes) = (
        read_frame(before)?,
        read_frame(after.ok_or("missing --after <bgra-file>")?)?,
    );
    let (changed, total) = registry
        .call::<DiffGrids, _>(
            &GridDiffer,
            GridDiffQuery {
                before: &before_bytes,
                after: &after_bytes,
                width: number(width, "--width")?,
                height: number(height, "--height")?,
                roi,
                cell_delta_threshold: threshold,
            },
        )
        .map_err(|e| format!("grid diff refused: {e:?}"))?
        .map_err(str::to_string)?;
    Ok(json!({ "changed_cells": changed, "total_abs_delta": total, "threshold": threshold }))
}

/// The JSON a plan preview takes.
#[derive(Debug, Deserialize)]
struct PlanInput {
    /// State the plan starts from.
    current: WorldState,
    /// State the plan must reach.
    goal: WorldState,
    /// Repertoire of actions.
    actions: Vec<GoapAction>,
}

fn plan_preview(registry: &MasterRegistry, json_text: &str) -> Result<Value, String> {
    if json_text.len() > MAX_PLAN_BYTES {
        return Err(format!("plan input exceeds {MAX_PLAN_BYTES} bytes"));
    }
    let input: PlanInput =
        serde_json::from_str(json_text).map_err(|e| format!("plan input is not valid: {e}"))?;
    if input.actions.len() > MAX_ACTIONS {
        return Err(format!("more than {MAX_ACTIONS} actions"));
    }
    let plan = registry
        .call::<PlanGoap, _>(
            &GoapPlanner::default(),
            GoapQuery {
                current: &input.current,
                goal: &input.goal,
                actions: &input.actions,
            },
        )
        .map_err(|e| format!("planning refused: {e:?}"))?;
    Ok(match plan {
        Some(steps) => json!({
            "reachable": true,
            "steps": steps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            "total_cost": steps.iter().map(|a| a.cost).sum::<f64>(),
            "note": "preview only; compare with the engine's routine, do not execute",
        }),
        None => json!({
            "reachable": false,
            "note": "no plan, or the search budget ran out (the planner does not distinguish them)",
        }),
    })
}

/// `--learn-row-font <labels.tsv> --width W --height H [--out font.json]`: learns the live
/// coordinate font that `read-position` checks tiled OCR against
/// (`games/<slug>/position-font-live.json`). Each line of `labels.tsv` is
/// `<frame.bgra><TAB><label>`, where the label is the coordinate line as a person read it from
/// that frame's image ("Position: 291, 92, 14"). Reports which frames taught glyphs and which
/// characters the font knows; a frame whose row or glyph count does not fit teaches nothing.
fn learn_row_font(
    labels: &str,
    width: Option<&str>,
    height: Option<&str>,
    out: Option<&str>,
) -> Result<Value, String> {
    let (w, h) = (number(width, "--width")?, number(height, "--height")?);
    let mut font = crate::position_hud::PositionFont {
        max_glyph_distance: Some(crate::position_hud::LIVE_FONT_MAX_GLYPH_DISTANCE),
        ..Default::default()
    };
    let mut frames = Vec::new();
    for line in read_text(labels)?.lines().filter(|l| !l.trim().is_empty()) {
        let (path, label) = line
            .split_once('\t')
            .ok_or_else(|| format!("'{line}' is not <frame><TAB><label>"))?;
        let bgra = read_frame(path)?;
        let learned = crate::position_hud::learn_row_font(&mut font, &bgra, w, h, label);
        frames.push(json!({ "frame": path, "label": label, "learned": learned }));
    }
    let known: String = font.glyphs.keys().collect();
    if let Some(out) = out {
        let text = serde_json::to_string_pretty(&font).map_err(|e| e.to_string())?;
        std::fs::write(out, text).map_err(|e| format!("write '{out}': {e}"))?;
    }
    Ok(json!({ "frames": frames, "glyphs": known, "out": out }))
}

/// `--position-plausibility <reads.jsonl>`: flags consecutive position reads that moved faster
/// than a player can (see `position_plausibility`). Works on measured-step receipts or any
/// JSON lines with `t_ms` and `xyz`; mark a respawn or teleport line `"discontinuity": true`.
/// Out of loop and veto-only: `suspect_pairs: 0` does not prove the reads right.
fn position_plausibility(text: &str) -> Result<Value, String> {
    let reads = crate::position_plausibility::reads_from_jsonl(text)?;
    let pairs = crate::position_plausibility::check_reads(&reads);
    let suspect = pairs.iter().filter(|p| !p.suspect.is_empty()).count();
    Ok(json!({ "reads": reads.len(), "pairs": pairs, "suspect_pairs": suspect }))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> MasterRegistry {
        let mut r = MasterRegistry::default();
        r.register(&[
            &REGISTRY,
            &maelstrom_core::multi_radix_frame::REGISTRY,
            &maelstrom_core::goap::REGISTRY,
            &crate::hud_scale::REGISTRY,
            &crate::ocr_words::REGISTRY,
        ])
        .unwrap();
        r
    }

    #[test]
    fn hud_scale_reports_no_scale_on_a_blank_frame_and_refuses_a_missing_calib() {
        let a = write("hud", &frame(1280, 720, false));
        let calib = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../games/minecraft/hud-calib.json"
        );
        let out = hud_scale(&a, Some(calib), Some("1280"), Some("720")).unwrap();
        assert!(out["detection"].is_null(), "{out}");
        assert!(hud_scale(&a, None, Some("1280"), Some("720")).is_err());
        assert!(hud_scale(&a, Some(calib), Some("1000"), Some("720")).is_err());
        let _ = std::fs::remove_file(a);
    }

    fn frame(width: u32, height: u32, bright_left_half: bool) -> Vec<u8> {
        let mut px = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let on = bright_left_half && x < width / 2;
                let i = ((y * width + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[if on { 255 } else { 0 }; 4]);
            }
        }
        px
    }

    fn write(name: &str, bytes: &[u8]) -> String {
        let path =
            std::env::temp_dir().join(format!("maelstrom-vision-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_changed_left_half_counts_exactly_half_the_grid_inside_the_roi() {
        let (a, b) = (
            write("a", &frame(128, 128, false)),
            write("b", &frame(128, 128, true)),
        );
        let out = grid_diff(
            &registry(),
            &a,
            Some(&b),
            Some("128"),
            Some("128"),
            None,
            None,
        )
        .unwrap();
        assert_eq!(out["changed_cells"], 64 * 32);
        let right = grid_diff(
            &registry(),
            &a,
            Some(&b),
            Some("128"),
            Some("128"),
            Some("32,0,64,64"),
            None,
        )
        .unwrap();
        assert_eq!(right["changed_cells"], 0);
        let same = grid_diff(
            &registry(),
            &a,
            Some(&a),
            Some("128"),
            Some("128"),
            None,
            None,
        )
        .unwrap();
        assert_eq!(same["changed_cells"], 0);
    }

    #[test]
    fn bad_sizes_rois_and_a_withdrawn_provider_are_refused() {
        let a = write("c", &frame(128, 128, false));
        let r = registry();
        assert!(grid_diff(&r, &a, Some(&a), Some("100"), Some("128"), None, None).is_err());
        assert!(grid_diff(
            &r,
            &a,
            Some(&a),
            Some("128"),
            Some("128"),
            Some("10,10,5,5"),
            None
        )
        .is_err());
        assert!(grid_diff(
            &r,
            &a,
            Some(&a),
            Some("128"),
            Some("128"),
            Some("1,2,3"),
            None
        )
        .is_err());
        assert!(grid_diff(
            &MasterRegistry::default(),
            &a,
            Some(&a),
            Some("128"),
            Some("128"),
            None,
            None
        )
        .is_err());
    }

    #[test]
    fn the_cheapest_plan_is_found_and_an_unreachable_goal_is_reported() {
        let mut have_key = WorldState::new();
        have_key.set("has_key", true);
        let mut open = WorldState::new();
        open.set("door_open", true);
        let actions = vec![
            GoapAction::new("get-key", 2.0).effect("has_key", true),
            GoapAction::new("open-door", 1.0)
                .require("has_key", true)
                .effect("door_open", true),
        ];
        let input =
            json!({ "current": WorldState::new(), "goal": open, "actions": actions }).to_string();
        let out = plan_preview(&registry(), &input).unwrap();
        assert_eq!(out["steps"], json!(["get-key", "open-door"]));
        assert_eq!(out["total_cost"], 3.0);
        let impossible =
            json!({ "current": WorldState::new(), "goal": have_key, "actions": [] }).to_string();
        assert_eq!(
            plan_preview(&registry(), &impossible).unwrap()["reachable"],
            false
        );
        assert!(plan_preview(&registry(), "not json").is_err());
    }
}
