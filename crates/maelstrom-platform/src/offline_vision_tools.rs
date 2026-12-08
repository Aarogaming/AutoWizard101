//! Offline commands over saved frames and recorded plans: a grid-level frame diff, HUD scale
//! detection, positioned OCR lines and a GOAP plan preview. The diff and the plan answer through the data service's registry, so withdrawing the provider refuses
//! the command. They read bounded files or typed JSON, send no input and open no client; a plan
//! is a preview to compare with the engine's real routine, never something to execute.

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

/// Runs `--grid-diff`, `--hud-scale`, `--ocr-lines` or `--plan-preview`, or returns `None`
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
