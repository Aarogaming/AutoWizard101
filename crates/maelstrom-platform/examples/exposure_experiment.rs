//! Exposure-period experiment for the visual invariant mask. Observe-only.
//!
//! `--capture --hwnd <HWND> --frames N --gap-ms G --out <dir>` saves N frames (downscaled 4x by
//! box averaging) as `f_###.bgra` plus `meta.json`.
//! `--analyze <dir> --boxes <x0,y0,x1,y1;...> --box-space <W>x<H>` scores, for each exposure
//! period, how well "constant" cells match the labeled UI boxes, for two methods:
//!   box: plain mean/range over every frame in the window (`visual_invariant::invariant_mask`);
//!   stacked: a running blend that folds each new frame into the previous composite at a fixed
//!            transparency (`alpha`), tracking a blended deviation per cell, so a long exposure is
//!            built from short ones in constant memory.
//! Several windows per period (different start frames) give the spread.

use maelstrom_platform::visual_invariant::{invariant_mask, GRID, STABLE_RANGE_MAX};
use serde_json::json;
use std::{env, error::Error, fs, thread, time::Duration};

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn downscale4(bgra: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (ow, oh) = (w / 4, h / 4);
    let mut out = vec![0u8; ow * oh * 4];
    for y in 0..oh {
        for x in 0..ow {
            for c in 0..4 {
                let mut s = 0u32;
                for dy in 0..4 {
                    for dx in 0..4 {
                        s += u32::from(bgra[((y * 4 + dy) * w + x * 4 + dx) * 4 + c]);
                    }
                }
                out[(y * ow + x) * 4 + c] = (s / 16) as u8;
            }
        }
    }
    (out, ow, oh)
}

fn cell_luma(bgra: &[u8], w: usize, h: usize) -> Vec<f64> {
    let mut sum = vec![0f64; GRID * GRID];
    let mut n = vec![0f64; GRID * GRID];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let l = 0.114 * f64::from(bgra[i])
                + 0.587 * f64::from(bgra[i + 1])
                + 0.299 * f64::from(bgra[i + 2]);
            let c = (y * GRID / h) * GRID + x * GRID / w;
            sum[c] += l;
            n[c] += 1.0;
        }
    }
    sum.iter().zip(&n).map(|(s, k)| s / k.max(1.0)).collect()
}

/// Scores a stable-cell set against the labeled UI cells: (precision, recall, f1).
fn score(stable: &[bool], ui: &[bool]) -> (f64, f64, f64) {
    let tp = stable.iter().zip(ui).filter(|(s, u)| **s && **u).count() as f64;
    let fp = stable.iter().zip(ui).filter(|(s, u)| **s && !**u).count() as f64;
    let fn_ = stable.iter().zip(ui).filter(|(s, u)| !**s && **u).count() as f64;
    let p = if tp + fp > 0.0 { tp / (tp + fp) } else { 0.0 };
    let r = if tp + fn_ > 0.0 { tp / (tp + fn_) } else { 0.0 };
    let f = if p + r > 0.0 {
        2.0 * p * r / (p + r)
    } else {
        0.0
    };
    (p, r, f)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--capture") {
        let hwnd: u64 = flag(&args, "--hwnd").ok_or("--hwnd")?.parse()?;
        let n: usize = flag(&args, "--frames").ok_or("--frames")?.parse()?;
        let gap: u64 = flag(&args, "--gap-ms").ok_or("--gap-ms")?.parse()?;
        let out = flag(&args, "--out").ok_or("--out")?;
        fs::create_dir_all(&out)?;
        let cap = maelstrom_platform::wgc_capture::WgcWindowCapturer::open_hwnd(hwnd)?;
        let (mut ow, mut oh) = (0, 0);
        let mut stamps = Vec::new();
        for i in 0..n {
            if i > 0 {
                thread::sleep(Duration::from_millis(gap));
            }
            let f = cap.grab_frame_with_timeout(2000)?.0.ok_or("no frame")?;
            let (small, w, h) = downscale4(&f.bgra, f.width as usize, f.height as usize);
            (ow, oh) = (w, h);
            stamps.push(f.frame_timestamp_ms);
            fs::write(format!("{out}/f_{i:03}.bgra"), small)?;
        }
        fs::write(
            format!("{out}/meta.json"),
            json!({"width": ow, "height": oh, "frames": n, "gap_ms": gap, "stamps_ms": stamps})
                .to_string(),
        )?;
        println!("captured {n} frames {ow}x{oh}");
        return Ok(());
    }
    let dir = flag(&args, "--analyze").ok_or("--capture or --analyze <dir>")?;
    let meta: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(format!("{dir}/meta.json"))?)?;
    let (w, h, n, gap) = (
        meta["width"].as_u64().ok_or("width")? as usize,
        meta["height"].as_u64().ok_or("height")? as usize,
        meta["frames"].as_u64().ok_or("frames")? as usize,
        meta["gap_ms"].as_u64().ok_or("gap")?,
    );
    let frames: Vec<Vec<u8>> = (0..n)
        .map(|i| fs::read(format!("{dir}/f_{i:03}.bgra")))
        .collect::<Result<_, _>>()?;
    // Labeled UI cells: a cell is UI when its center lies inside any box.
    let space = flag(&args, "--box-space").ok_or("--box-space WxH")?;
    let (bw, bh) = space.split_once('x').ok_or("WxH")?;
    let (bw, bh): (f64, f64) = (bw.parse()?, bh.parse()?);
    let boxes: Vec<[f64; 4]> = flag(&args, "--boxes")
        .ok_or("--boxes")?
        .split(';')
        .map(|b| {
            let v: Vec<f64> = b
                .split(',')
                .map(|s| s.trim().parse().unwrap_or(0.0))
                .collect();
            [v[0] / bw, v[1] / bh, v[2] / bw, v[3] / bh]
        })
        .collect();
    let ui: Vec<bool> = (0..GRID * GRID)
        .map(|c| {
            let (cx, cy) = ((c % GRID) as f64 + 0.5, (c / GRID) as f64 + 0.5);
            let (u, v) = (cx / GRID as f64, cy / GRID as f64);
            boxes
                .iter()
                .any(|b| u >= b[0] && u < b[2] && v >= b[1] && v < b[3])
        })
        .collect();
    let lumas: Vec<Vec<f64>> = frames.iter().map(|f| cell_luma(f, w, h)).collect();
    let mut rows = Vec::new();
    let mut k = 2usize;
    while k <= n {
        let starts: Vec<usize> = if k == n {
            vec![0]
        } else {
            (0..5).map(|j| j * (n - k) / 4).collect()
        };
        let (mut box_f, mut st_f, mut box_p, mut box_r, mut st_p, mut st_r) = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let mut changed = Vec::new();
        for &s in &starts {
            let refs: Vec<&[u8]> = frames[s..s + k].iter().map(Vec::as_slice).collect();
            let m = invariant_mask(&refs, w as u32, h as u32)?;
            let stable: Vec<bool> = (0..GRID * GRID)
                .map(|c| m.stable(c % GRID, c / GRID))
                .collect();
            let (p, r, f) = score(&stable, &ui);
            box_p.push(p);
            box_r.push(r);
            box_f.push(f);
            changed.push(f64::from(m.changed_permille));
            // Stacked: blend each frame in at alpha = 2/(k+1) (same effective span as k frames),
            // tracking blended mean and blended absolute deviation per cell.
            let alpha = 2.0 / (k as f64 + 1.0);
            let mut mean = lumas[s].clone();
            let mut dev = vec![0f64; GRID * GRID];
            for l in &lumas[s + 1..s + k] {
                for c in 0..GRID * GRID {
                    let d = (l[c] - mean[c]).abs();
                    dev[c] = (1.0 - alpha) * dev[c] + alpha * d;
                    mean[c] = (1.0 - alpha) * mean[c] + alpha * l[c];
                }
            }
            // Deviation threshold matched to the box method's range cutoff (range ~ 2x mean dev).
            let st: Vec<bool> = dev
                .iter()
                .map(|d| *d <= f64::from(STABLE_RANGE_MAX) / 2.0)
                .collect();
            let (p, r, f) = score(&st, &ui);
            st_p.push(p);
            st_r.push(r);
            st_f.push(f);
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let spread = |v: &[f64]| {
            v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min)
        };
        rows.push(json!({
            "frames": k,
            "period_s": (k - 1) as f64 * gap as f64 / 1000.0,
            "windows": starts.len(),
            "changed_permille": mean(&changed),
            "box": {"precision": mean(&box_p), "recall": mean(&box_r), "f1": mean(&box_f), "f1_spread": spread(&box_f)},
            "stacked": {"precision": mean(&st_p), "recall": mean(&st_r), "f1": mean(&st_f), "f1_spread": spread(&st_f)},
        }));
        k = if k < 4 { k + 1 } else { k * 3 / 2 };
        if k > n && rows.last().is_some_and(|r| r["frames"] != n) {
            k = n;
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"ui_cells": ui.iter().filter(|u| **u).count(), "rows": rows})
        )?
    );
    Ok(())
}
