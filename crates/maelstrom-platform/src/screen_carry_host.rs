//! Host side of [`maelstrom_core::screen_carry`]: reads a pack's `screen-carry.json` and
//! `hud-calib.json`, judges one saved BGRA frame from a new executable, and on a carry writes a
//! screen-only admission under the host's data directory.
//!
//! Why it exists: when the game updates, the onboarding host saves one frame of the new build
//! (`<data-dir>/observed-builds/<sha>/latest.bgra`). This module turns that frame into a
//! decision without an agent: the screen sensors carry over, or the build stays held.
//!
//! Boundaries: reads files only, writes only `<data-dir>/build-admissions/<sha>.json`, never a
//! pack file. The admission is scoped to the screen; memory bindings keep their own pin and the
//! memory reader still refuses the new build. A hold writes nothing.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use maelstrom_core::screen_carry::{
    judge, Canary, CarryVerdict, ColourSignature, Rect, ScreenAdmission, ScreenCarryPolicy,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Screen carry-over for saved new-build frames.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.build.screen-carry",
        inputs: &["pack-workspace", "observed-build-frame"],
        outputs: &["screen-admission"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.build.screen-carry", "core.hash.sha256"],
};

/// Pack policy file name.
pub const POLICY_FILE: &str = "screen-carry.json";

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("read {}: {e}", p.display()))
}

fn read_frame(path: &Path, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let bgra = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if bgra.len() != width as usize * height as usize * 4 {
        return Err(format!(
            "{} holds {} bytes, not a {width}x{height} BGRA8 frame",
            path.display(),
            bgra.len()
        ));
    }
    Ok(bgra)
}

fn rois(ws_dir: &Path, width: u32, height: u32) -> Result<BTreeMap<String, Rect>, String> {
    let calib = read(&ws_dir.join("hud-calib.json"))?;
    Ok(
        crate::adapter_sensors::parse_hud_calib_rois(&calib, width, height, None)?
            .into_iter()
            .map(|(k, r)| {
                (
                    k,
                    Rect {
                        x: r.x,
                        y: r.y,
                        width: r.width,
                        height: r.height,
                    },
                )
            })
            .collect(),
    )
}

/// Writes beside the target and renames over it, so a reader never sees a partial record.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("admission path has no parent")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))
}

/// Where a build's screen admission lives.
pub fn admission_path(data_root: &Path, observed_sha256: &str) -> PathBuf {
    data_root
        .join("build-admissions")
        .join(format!("{observed_sha256}.json"))
}

/// True when a stored, well-formed screen admission covers `observed_sha256`.
pub fn screen_admitted(data_root: &Path, observed_sha256: &str) -> bool {
    std::fs::read_to_string(admission_path(data_root, observed_sha256))
        .is_ok_and(|raw| ScreenAdmission::admits(&raw, observed_sha256))
}

/// Judges a saved frame of build `observed_sha256` against the pack in `ws_dir`. On a carry and
/// a `data_root`, writes the admission. Returns the verdict and, when written, its path.
pub fn carry_frame(
    ws_dir: &Path,
    data_root: Option<&Path>,
    observed_sha256: &str,
    frame_path: &Path,
    width: u32,
    height: u32,
) -> Result<serde_json::Value, String> {
    let policy = ScreenCarryPolicy::from_json(&read(&ws_dir.join(POLICY_FILE))?)?;
    let bgra = read_frame(frame_path, width, height)?;
    let verdict = judge(&policy, &bgra, width, height, &rois(ws_dir, width, height)?);
    let frame_sha = maelstrom_core::virtual_patch::sha256_hex(&bgra);
    let mut written = None;
    if let (Some(root), Some(record)) = (
        data_root,
        ScreenAdmission::from_verdict(&policy, observed_sha256, &frame_sha, &verdict),
    ) {
        let path = admission_path(root, observed_sha256);
        let bytes = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
        write_atomic(&path, &bytes)?;
        written = Some(path.display().to_string());
    }
    Ok(serde_json::json!({
        "ok": matches!(verdict, CarryVerdict::Carry { .. }),
        "observed_sha256": observed_sha256,
        "frame_sha256": frame_sha,
        "verdict": verdict,
        "admission": written,
        "scope": "screen",
    }))
}

/// One saved reference frame: top-down BGRA8 file and its size.
pub struct ReferenceFrame {
    /// BGRA8 file.
    pub path: PathBuf,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// Records a policy whose canary references are the mean signature over `frames`.
///
/// Why a mean: each ROI box also holds scenery behind the HUD element. Averaging in-world frames
/// from many scenes and builds keeps the HUD element and washes out the scenery. On 2026-12-11,
/// a mean over 9 W101 recordings scored 8 held-out in-world frames from other builds at
/// 0.69-0.80, and 25 frames of other screens and games at most 0.28.
pub fn record_policy(
    ws_dir: &Path,
    reference_sha256: &str,
    frames: &[ReferenceFrame],
    canary_rois: &[String],
    min_match: f32,
) -> Result<ScreenCarryPolicy, String> {
    if frames.is_empty() {
        return Err("record needs at least one reference frame".into());
    }
    let mut sums: Vec<Vec<f32>> =
        vec![vec![0.0; maelstrom_core::screen_carry::BINS]; canary_rois.len()];
    for f in frames {
        let bgra = read_frame(&f.path, f.width, f.height)?;
        let map = rois(ws_dir, f.width, f.height)?;
        for (roi, sum) in canary_rois.iter().zip(sums.iter_mut()) {
            let rect = *map
                .get(roi)
                .ok_or_else(|| format!("ROI {roi} is not in hud-calib.json"))?;
            let sig = ColourSignature::measure(&bgra, f.width, f.height, rect)?;
            for (acc, v) in sum.iter_mut().zip(sig.0) {
                *acc += v / frames.len() as f32;
            }
        }
    }
    let canaries = canary_rois
        .iter()
        .zip(sums)
        .map(|(roi, sum)| Canary {
            roi: roi.clone(),
            reference: ColourSignature(sum).rounded(),
        })
        .collect();
    let policy = ScreenCarryPolicy {
        schema_version: 1,
        reference_build_sha256: reference_sha256.to_string(),
        min_match,
        canaries,
    };
    // Round-trip through the validator so a recorded policy is always loadable.
    ScreenCarryPolicy::from_json(&serde_json::to_string(&policy).map_err(|e| e.to_string())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "10cf58951f433528657fbbdf4f4b3a172e8dbd6c0b3e1d1f9c15364e1bab0ac4";
    const NEW: &str = "aaaa58951f433528657fbbdf4f4b3a172e8dbd6c0b3e1d1f9c15364e1bab0ac4";

    /// 1280x720 frame with W101-sized orbs where the real pack's hud-calib puts them.
    fn orb_frame(shift: u32) -> Vec<u8> {
        let (w, h) = (1280u32, 720u32);
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let d =
                    |cx: f32, cy: f32| ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                let px = if d(39.0 + shift as f32, 656.0) < 26.0 {
                    [25, 30, 220]
                } else if d(78.0 + shift as f32, 676.0) < 19.0 {
                    [225, 55, 40]
                } else {
                    [120, 150, 170]
                };
                out[i..i + 4].copy_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        out
    }

    #[test]
    fn real_pack_rois_carry_an_unchanged_hud_and_hold_a_moved_one() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().join("w101");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/w101/hud-calib.json"),
            ws.join("hud-calib.json"),
        )
        .unwrap();
        let reference = tmp.path().join("ref.bgra");
        std::fs::write(&reference, orb_frame(0)).unwrap();
        let roi_keys = vec!["hud.health".to_string(), "hud.mana".to_string()];
        let frames = [ReferenceFrame {
            path: reference.clone(),
            width: 1280,
            height: 720,
        }];
        let policy = record_policy(&ws, SHA, &frames, &roi_keys, 0.6).unwrap();
        std::fs::write(
            ws.join(POLICY_FILE),
            serde_json::to_string(&policy).unwrap(),
        )
        .unwrap();

        let data = tmp.path().join("data");
        let same = carry_frame(&ws, Some(&data), NEW, &reference, 1280, 720).unwrap();
        assert_eq!(same["ok"], true, "{same}");
        assert!(screen_admitted(&data, NEW));
        assert!(!screen_admitted(&data, SHA));

        let moved_path = tmp.path().join("moved.bgra");
        std::fs::write(&moved_path, orb_frame(400)).unwrap();
        let other = NEW.replace('a', "b");
        let moved = carry_frame(&ws, Some(&data), &other, &moved_path, 1280, 720).unwrap();
        assert_eq!(moved["ok"], false, "{moved}");
        assert!(!screen_admitted(&data, &other), "a hold must write nothing");

        assert!(carry_frame(&ws, Some(&data), NEW, &reference, 1280, 719).is_err());
    }
}
