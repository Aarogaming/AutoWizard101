//! Observe-only probe for the HUD phase gate: captures one WGC frame from a window (or reads a
//! saved BGRA file), resolves the pack's HUD ROIs, and prints the gameplay-phase evidence score
//! and the gated sensor readings. Sends no input. Used to calibrate `GAMEPLAY_SLOT_ROW_MIN_SCORE`
//! on real frames (main menu as the negative, in-world as the positive).
//!
//! Usage: `hud_phase_probe --hwnd <HWND> --pack games/minecraft [--save <out.bgra>]`
//!        `hud_phase_probe --frame <in.bgra> <W> <H> --pack games/minecraft`

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_platform::adapter_sensors::{
    detect_phase_references, evaluate_manifest_sensors, parse_hud_calib_rois,
    slot_row_evidence_bgra,
};
use serde_json::json;
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let pack = PathBuf::from(flag("--pack").ok_or("--pack <dir> is required")?);
    let (bgra, w, h, stamp) = if let Some(hwnd) = flag("--hwnd") {
        let cap = maelstrom_platform::wgc_capture::WgcWindowCapturer::open_hwnd(hwnd.parse()?)?;
        let f = cap
            .grab_frame_with_timeout(5000)?
            .0
            .ok_or("no fresh frame")?;
        (f.bgra, f.width, f.height, Some(f.frame_timestamp_ms))
    } else if let Some(i) = args.iter().position(|a| a == "--frame") {
        let path = args.get(i + 1).ok_or("--frame <file> <W> <H>")?;
        let w: u32 = args.get(i + 2).ok_or("width")?.parse()?;
        let h: u32 = args.get(i + 3).ok_or("height")?.parse()?;
        (fs::read(path)?, w, h, None)
    } else {
        return Err("expected --hwnd <HWND> or --frame <file> <W> <H>".into());
    };
    if let Some(out) = flag("--save") {
        fs::write(&out, &bgra)?;
    }
    let manifest: AdapterManifest =
        serde_json::from_str(&fs::read_to_string(pack.join("manifest.json"))?)?;
    let rois = parse_hud_calib_rois(
        &fs::read_to_string(pack.join("hud-calib.json"))?,
        w,
        h,
        None,
    )?;
    let hotbar = rois
        .get("hud.hotbar")
        .map(|r| slot_row_evidence_bgra(&bgra, w, h, *r, 9));
    let readings = evaluate_manifest_sensors(&manifest, &rois, &bgra, w, h);
    let report = json!({
        "width": w,
        "height": h,
        "frame_timestamp_ms": stamp,
        "hotbar_roi": rois.get("hud.hotbar"),
        "hotbar_evidence": hotbar.map(|r| r.map_err(|e| e.to_string())),
        "phase_references": detect_phase_references(&rois, &bgra, w, h, 0),
        "readings": readings,
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
