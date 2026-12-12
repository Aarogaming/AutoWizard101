#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `screen_carry`: decides, without an agent, whether a game update left the screen sensors
//! where the pack expects them, so screen-only work can carry on across the update.
//!
//! The owner (2026-12-11): Maelstrom must update itself when the game restarts on a new build,
//! without an AI doing the review each time. W101 builds rarely change the screen (an outfit, a
//! new enemy, a holiday). What a build *can* move is the HUD, and that is checkable from pixels.
//!
//! # What it checks
//! A pack's `screen-carry.json` names canary ROIs (keys the pack's ROI map already resolves,
//! such as `hud.health`; the rectangles keep their one home in the ROI map) and, for each, a
//! colour signature recorded on the reference build. A frame from the new build is measured on
//! the same ROIs. Every canary must reach `min_match` histogram intersection for a
//! [`CarryVerdict::Carry`]; any miss, missing ROI or malformed frame is a [`CarryVerdict::Hold`].
//!
//! # What it grants
//! A carry admits the new executable digest for **screen** sensors only. It never touches the
//! memory plane: memory bindings carry their own build pin and the memory reader refuses a
//! mismatched build, so client reads stay off until a reviewed diff re-pins them. It writes no
//! pack file and changes no actuation permission.
//!
//! # Fails closed
//! A hold is not an error state the host can ignore: the build stays unadmitted and the next
//! capture (another scene, another restart) is judged again. The verdict never relaxes the
//! threshold or skips a canary.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, ModuleRegistry};

/// Screen carry-over judgement offered to the onboarding host.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.build.screen-carry",
        inputs: &["screen-carry-policy", "bgra-frame", "roi-rects"],
        outputs: &["carry-verdict", "screen-admission"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Levels per colour channel. 4 levels (64 bins) ignore anti-aliasing, digit changes and
/// small lighting shifts while still separating a red orb from a blue one or from scenery.
pub const LEVELS: usize = 4;
/// Histogram bins: `LEVELS`^3.
pub const BINS: usize = LEVELS * LEVELS * LEVELS;
/// Canary cap; a policy with more is a mistake, not a stronger check.
pub const MAX_CANARIES: usize = 16;

/// Normalised 64-bin BGR colour histogram of one ROI. Sums to 1 when measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColourSignature(pub Vec<f32>);

/// Pixel rectangle inside a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl ColourSignature {
    /// Measures a top-down BGRA8 frame inside `rect`. Errors on a short buffer or an empty or
    /// out-of-frame rect.
    pub fn measure(bgra: &[u8], width: u32, height: u32, rect: Rect) -> Result<Self, String> {
        let need = width as usize * height as usize * 4;
        if width == 0 || height == 0 || bgra.len() < need {
            return Err(format!(
                "frame {width}x{height} needs {need} bytes, has {}",
                bgra.len()
            ));
        }
        let x2 = rect.x.checked_add(rect.width).filter(|&v| v <= width);
        let y2 = rect.y.checked_add(rect.height).filter(|&v| v <= height);
        let (Some(x2), Some(y2)) = (x2, y2) else {
            return Err("canary rect leaves the frame".into());
        };
        if rect.width == 0 || rect.height == 0 {
            return Err("canary rect is empty".into());
        }
        let mut bins = [0u32; BINS];
        let q = |v: u8| v as usize * LEVELS / 256;
        for y in rect.y..y2 {
            let row = y as usize * width as usize * 4;
            for x in rect.x..x2 {
                let i = row + x as usize * 4;
                bins[(q(bgra[i]) * LEVELS + q(bgra[i + 1])) * LEVELS + q(bgra[i + 2])] += 1;
            }
        }
        let total = (rect.width as f32) * (rect.height as f32);
        Ok(Self(bins.iter().map(|&b| b as f32 / total).collect()))
    }

    /// Histogram intersection in `[0, 1]`; 1 is an identical colour make-up.
    pub fn intersection(&self, other: &Self) -> f32 {
        self.0
            .iter()
            .zip(other.0.iter())
            .map(|(a, b)| a.min(*b))
            .sum()
    }

    /// Rounds bins to 4 decimals for a stable, reviewable policy file.
    pub fn rounded(&self) -> Self {
        Self(
            self.0
                .iter()
                .map(|v| (v * 10_000.0).round() / 10_000.0)
                .collect(),
        )
    }
}

/// One canary: a ROI key the pack's ROI map resolves, with its reference signature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Canary {
    /// ROI key, e.g. `hud.health`.
    pub roi: String,
    /// Signature recorded on the reference build.
    pub reference: ColourSignature,
}

/// A pack's `screen-carry.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenCarryPolicy {
    /// Always 1.
    pub schema_version: u32,
    /// Full SHA-256 of the executable the references were recorded on.
    pub reference_build_sha256: String,
    /// Minimum intersection every canary must reach.
    pub min_match: f32,
    /// Canaries; all must pass.
    pub canaries: Vec<Canary>,
}

impl ScreenCarryPolicy {
    /// Parses and validates a policy document.
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let p: Self = serde_json::from_str(raw).map_err(|e| format!("screen-carry.json: {e}"))?;
        if p.schema_version != 1 {
            return Err("screen-carry.json: schema_version must be 1".into());
        }
        if !is_sha256(&p.reference_build_sha256) {
            return Err("screen-carry.json: reference_build_sha256 must be 64 hex digits".into());
        }
        // Below 0.5 a scene change could pass; above 0.99 digit and lighting noise holds forever.
        if !(0.5..=0.99).contains(&p.min_match) {
            return Err("screen-carry.json: min_match must be within 0.5..=0.99".into());
        }
        if p.canaries.is_empty() || p.canaries.len() > MAX_CANARIES {
            return Err(format!(
                "screen-carry.json: 1..={MAX_CANARIES} canaries required"
            ));
        }
        for c in &p.canaries {
            let sum: f32 = c.reference.0.iter().sum();
            if c.reference.0.len() != BINS || !(0.98..=1.02).contains(&sum) {
                return Err(format!(
                    "screen-carry.json: canary '{}' needs {BINS} bins summing to 1",
                    c.roi
                ));
            }
        }
        Ok(p)
    }
}

/// Outcome of judging one frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum CarryVerdict {
    /// Every canary matched: the screen sensors carry over to the new build.
    Carry {
        /// Intersection per canary ROI.
        scores: BTreeMap<String, f32>,
    },
    /// Not admitted from this frame; judge a later frame.
    Hold {
        /// Why, naming the canary.
        reason: String,
        /// Intersections measured before the hold.
        scores: BTreeMap<String, f32>,
    },
}

/// Judges one frame of the new build. `rois` is the pack's ROI map resolved for this frame.
pub fn judge(
    policy: &ScreenCarryPolicy,
    bgra: &[u8],
    width: u32,
    height: u32,
    rois: &BTreeMap<String, Rect>,
) -> CarryVerdict {
    let mut scores = BTreeMap::new();
    for c in &policy.canaries {
        let Some(&rect) = rois.get(&c.roi) else {
            return CarryVerdict::Hold {
                reason: format!("canary ROI '{}' is not in the pack's ROI map", c.roi),
                scores,
            };
        };
        let sig = match ColourSignature::measure(bgra, width, height, rect) {
            Ok(s) => s,
            Err(e) => {
                return CarryVerdict::Hold {
                    reason: format!("canary '{}': {e}", c.roi),
                    scores,
                }
            }
        };
        let score = (sig.intersection(&c.reference) * 1000.0).round() / 1000.0;
        scores.insert(c.roi.clone(), score);
        if score < policy.min_match {
            return CarryVerdict::Hold {
                reason: format!(
                    "canary '{}' matched {score} < {}; the HUD moved or this frame shows another scene",
                    c.roi, policy.min_match
                ),
                scores,
            };
        }
    }
    CarryVerdict::Carry { scores }
}

/// Durable record that a build was admitted for screen sensors. Written by the host under its
/// data directory, never into the pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenAdmission {
    /// Always 1.
    pub schema_version: u32,
    /// Always `screen`: memory and actuation are not admitted by this record.
    pub scope: String,
    /// Executable digest admitted.
    pub observed_sha256: String,
    /// Reference build the canaries came from.
    pub carried_from_sha256: String,
    /// SHA-256 of the judged frame's bytes.
    pub frame_sha256: String,
    /// Canary scores.
    pub scores: BTreeMap<String, f32>,
}

impl ScreenAdmission {
    /// Builds a record from a carry verdict; `None` for a hold.
    pub fn from_verdict(
        policy: &ScreenCarryPolicy,
        observed_sha256: &str,
        frame_sha256: &str,
        verdict: &CarryVerdict,
    ) -> Option<Self> {
        let CarryVerdict::Carry { scores } = verdict else {
            return None;
        };
        Some(Self {
            schema_version: 1,
            scope: "screen".to_string(),
            observed_sha256: observed_sha256.to_string(),
            carried_from_sha256: policy.reference_build_sha256.clone(),
            frame_sha256: frame_sha256.to_string(),
            scores: scores.clone(),
        })
    }

    /// Parses a stored record and checks it admits `observed_sha256` for the screen.
    pub fn admits(raw: &str, observed_sha256: &str) -> bool {
        serde_json::from_str::<Self>(raw).is_ok_and(|a| {
            a.schema_version == 1
                && a.scope == "screen"
                && a.observed_sha256 == observed_sha256
                && is_sha256(observed_sha256)
        })
    }
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "10cf58951f433528657fbbdf4f4b3a172e8dbd6c0b3e1d1f9c15364e1bab0ac4";

    fn frame(w: u32, h: u32, paint: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let [b, g, r] = paint(x, y);
                out.extend_from_slice(&[b, g, r, 255]);
            }
        }
        out
    }

    fn policy_for(bgra: &[u8], w: u32, h: u32, rois: &BTreeMap<String, Rect>) -> ScreenCarryPolicy {
        ScreenCarryPolicy {
            schema_version: 1,
            reference_build_sha256: SHA.into(),
            min_match: 0.6,
            canaries: rois
                .iter()
                .map(|(k, r)| Canary {
                    roi: k.clone(),
                    reference: ColourSignature::measure(bgra, w, h, *r).unwrap().rounded(),
                })
                .collect(),
        }
    }

    fn orb_frame(orb_x: u32) -> Vec<u8> {
        frame(64, 64, |x, y| {
            if (orb_x..orb_x + 10).contains(&x) && y >= 50 {
                [20, 20, 220] // red orb
            } else {
                [90, 140, 160] // scenery
            }
        })
    }

    fn rois() -> BTreeMap<String, Rect> {
        BTreeMap::from([(
            "hud.health".to_string(),
            Rect {
                x: 0,
                y: 50,
                width: 10,
                height: 14,
            },
        )])
    }

    #[test]
    fn unchanged_hud_carries_and_a_moved_hud_holds() {
        let reference = orb_frame(0);
        let policy = policy_for(&reference, 64, 64, &rois());
        let raw = serde_json::to_string(&policy).unwrap();
        let policy = ScreenCarryPolicy::from_json(&raw).unwrap();

        let same = judge(&policy, &orb_frame(0), 64, 64, &rois());
        assert!(matches!(same, CarryVerdict::Carry { .. }), "{same:?}");
        let record = ScreenAdmission::from_verdict(&policy, SHA, "ab", &same).unwrap();
        let stored = serde_json::to_string(&record).unwrap();
        assert!(ScreenAdmission::admits(&stored, SHA));
        assert!(!ScreenAdmission::admits(&stored, &SHA.replace('1', "2")));

        let moved = judge(&policy, &orb_frame(30), 64, 64, &rois());
        assert!(matches!(moved, CarryVerdict::Hold { .. }), "{moved:?}");
        assert!(ScreenAdmission::from_verdict(&policy, SHA, "ab", &moved).is_none());
    }

    #[test]
    fn missing_roi_short_frame_and_bad_policies_hold_or_fail() {
        let reference = orb_frame(0);
        let policy = policy_for(&reference, 64, 64, &rois());
        assert!(matches!(
            judge(&policy, &reference, 64, 64, &BTreeMap::new()),
            CarryVerdict::Hold { .. }
        ));
        assert!(matches!(
            judge(&policy, &reference[..100], 64, 64, &rois()),
            CarryVerdict::Hold { .. }
        ));
        let mut loose = policy.clone();
        loose.min_match = 0.1;
        assert!(ScreenCarryPolicy::from_json(&serde_json::to_string(&loose).unwrap()).is_err());
        let mut empty = policy.clone();
        empty.canaries.clear();
        assert!(ScreenCarryPolicy::from_json(&serde_json::to_string(&empty).unwrap()).is_err());
        let mut short = policy;
        short.canaries[0].reference.0.truncate(8);
        assert!(ScreenCarryPolicy::from_json(&serde_json::to_string(&short).unwrap()).is_err());
        assert!(!ScreenAdmission::admits("{}", SHA));
    }
}
