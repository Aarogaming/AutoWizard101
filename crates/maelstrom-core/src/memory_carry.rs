#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `memory_carry`: decides, without an agent, whether a pack's memory bindings still read
//! coherent values on a new game build, so read-only client telemetry carries across the update.
//!
//! The owner (2026-12-11): instead of a decompile per launcher patch, take a memory diff from
//! the running client; "if everything still aligns, great". Build strictness applies only when
//! something actually breaks.
//!
//! # What it checks
//! The host evaluates the pack's `memory-bindings.json` against the live client several times
//! (profile pin rebased to the observed build by [`rebase_profile`]; the existing evaluator still
//! applies bounds, equality fences and pointer checks). This module judges those samples against
//! the pack's `memory-carry.json`:
//! - every binding the evaluator reads (Candidate or Verified) has at least one check: an
//!   unchecked binding is never carried, and at least one binding must be judged;
//! - every binding decodes in every sample (any refusal holds);
//! - each [`ValueCheck`] passes: a zone path still looks like a path and stays put, a pose is
//!   non-zero and moves continuously, and so on.
//!
//! A pointer chain whose offsets moved usually faults, reads garbage floats far outside bounds,
//! or reads text that is not a path. A chain that still lands on the same object passes.
//!
//! # What it grants
//! A carry admits the observed digest for **read-only memory telemetry** only. It never permits
//! hooks, writes or input, and it requires the screen to be admitted first (the host checks).
//! A hold writes nothing; the next attach samples again.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, ModuleRegistry};
use crate::logical_contract::LogicalValue;
use crate::memory_plane::{MemoryPlaneProfile, MemoryPlaneReadReport};
use crate::mimicry::BindingStatus;

/// Memory carry-over judgement offered to the onboarding host.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.build.memory-carry",
        inputs: &["memory-carry-policy", "memory-plane-read-reports"],
        outputs: &["memory-carry-verdict", "memory-admission"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.memory.profile-bindings"],
};

/// Sample count bounds: one sample cannot show continuity; 50 is far past what any check needs.
const SAMPLE_RANGE: core::ops::RangeInclusive<u32> = 2..=50;
/// Interval bounds in milliseconds: fast enough to bound a step, slow enough to see change.
const INTERVAL_RANGE: core::ops::RangeInclusive<u32> = 50..=2000;

/// One check on a binding's decoded values across samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValueCheck {
    /// Decoding in every sample is the whole check (bounds and fences already applied).
    Decodes,
    /// Every sample is identical (a zone name while standing in one zone).
    Stable,
    /// A float or vector is never exactly zero in every component (a zeroed block is not data).
    NonZero,
    /// Consecutive samples differ by at most `max_step` (Euclidean for vectors).
    Continuous {
        /// Largest plausible change between two samples.
        max_step: f64,
    },
    /// Text made of at least `min_segments` non-empty `[A-Za-z0-9_]` segments.
    Path {
        /// Segment separator, e.g. `/`.
        separator: String,
        /// Minimum segment count.
        min_segments: u32,
    },
}

/// A pack's `memory-carry.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryCarryPolicy {
    /// Always 1.
    pub schema_version: u32,
    /// Samples to take.
    pub samples: u32,
    /// Milliseconds between samples.
    pub interval_ms: u32,
    /// Checks per binding key; every binding in the profile needs an entry.
    pub checks: BTreeMap<String, Vec<ValueCheck>>,
    /// When the shipped root fails, search this many bytes either side of it, in 8-byte steps,
    /// for the one static slot whose whole chain passes every check (0 = no search). A search
    /// bound, not a game fact: small patches shift globals, not the offsets after the root.
    #[serde(default)]
    pub root_search_bytes: u64,
}

impl MemoryCarryPolicy {
    /// Parses and validates a policy document.
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let p: Self = serde_json::from_str(raw).map_err(|e| format!("memory-carry.json: {e}"))?;
        if p.schema_version != 1 {
            return Err("memory-carry.json: schema_version must be 1".into());
        }
        // 1 MiB either side bounds the read budget to 256 Ki candidate slots.
        if p.root_search_bytes > 0x10_0000 || p.root_search_bytes % 8 != 0 {
            return Err(
                "memory-carry.json: root_search_bytes must be a multiple of 8, <= 0x100000".into(),
            );
        }
        if !SAMPLE_RANGE.contains(&p.samples) || !INTERVAL_RANGE.contains(&p.interval_ms) {
            return Err("memory-carry.json: samples 2..=50 and interval_ms 50..=2000".into());
        }
        for (key, checks) in &p.checks {
            if checks.is_empty() {
                return Err(format!("memory-carry.json: '{key}' has no checks"));
            }
            for c in checks {
                match c {
                    ValueCheck::Continuous { max_step } if !(*max_step > 0.0) => {
                        return Err(format!("memory-carry.json: '{key}' max_step must be > 0"))
                    }
                    ValueCheck::Path {
                        separator,
                        min_segments,
                    } if separator.is_empty() || *min_segments == 0 => {
                        return Err(format!("memory-carry.json: '{key}' path check is empty"))
                    }
                    _ => {}
                }
            }
        }
        Ok(p)
    }
}

/// Outcome of judging a run of samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum MemoryCarryVerdict {
    /// Every binding decoded and passed its checks in every sample.
    Carry {
        /// Binding keys carried.
        carried: Vec<String>,
    },
    /// Not admitted from these samples.
    Hold {
        /// Why, naming the binding and check.
        reason: String,
    },
}

/// Returns `profile` pinned to `observed_sha256`, keeping its `<edition>-sha256:` prefix.
pub fn rebase_profile(profile: &MemoryPlaneProfile, observed_sha256: &str) -> MemoryPlaneProfile {
    let mut out = profile.clone();
    out.pinned_build_fingerprint = match profile.pinned_build_fingerprint.rsplit_once("sha256:") {
        Some((prefix, _)) => format!("{prefix}sha256:{observed_sha256}"),
        None => observed_sha256.to_string(),
    };
    out
}

/// Distinct module RVAs the profile's readable (Candidate or Verified) chains start from.
pub fn roots(profile: &MemoryPlaneProfile) -> Result<alloc::collections::BTreeSet<u64>, String> {
    profile
        .bindings
        .values()
        .filter(|b| matches!(b.status, BindingStatus::Candidate | BindingStatus::Verified))
        .map(|b| {
            b.offsets
                .first()
                .ok_or("empty offset chain".to_string())?
                .to_rva_u64()
        })
        .collect()
}

/// Returns `profile` with every chain that starts at `old_rva` starting at `new_rva` instead.
pub fn move_root(profile: &MemoryPlaneProfile, old_rva: u64, new_rva: u64) -> MemoryPlaneProfile {
    let mut out = profile.clone();
    for b in out.bindings.values_mut() {
        if b.offsets.first().and_then(|o| o.to_rva_u64().ok()) == Some(old_rva) {
            b.offsets[0] = crate::memory_plane::OffsetSpec::Hex(format!("0x{new_rva:08X}"));
        }
    }
    out
}

fn hold(reason: String) -> MemoryCarryVerdict {
    MemoryCarryVerdict::Hold { reason }
}

fn components(v: &LogicalValue) -> Option<Vec<f64>> {
    match v {
        LogicalValue::Float(f) => Some(alloc::vec![*f]),
        LogicalValue::Int(i) => Some(alloc::vec![*i as f64]),
        LogicalValue::Vec3(xyz) => Some(xyz.to_vec()),
        _ => None,
    }
}

fn check_one(key: &str, check: &ValueCheck, values: &[&LogicalValue]) -> Result<(), String> {
    match check {
        ValueCheck::Decodes => Ok(()),
        ValueCheck::Stable => {
            if values.windows(2).all(|w| w[0] == w[1]) {
                Ok(())
            } else {
                Err(format!("'{key}' changed between samples"))
            }
        }
        ValueCheck::NonZero => {
            for v in values {
                let c = components(v).ok_or(format!("'{key}' is not numeric"))?;
                if c.iter().all(|x| *x == 0.0) {
                    return Err(format!("'{key}' read all zeros"));
                }
            }
            Ok(())
        }
        ValueCheck::Continuous { max_step } => {
            for w in values.windows(2) {
                let (a, b) = (components(w[0]), components(w[1]));
                let (Some(a), Some(b)) = (a, b) else {
                    return Err(format!("'{key}' is not numeric"));
                };
                let step = libm_sqrt(a.iter().zip(&b).map(|(x, y)| (x - y) * (x - y)).sum());
                if step > *max_step {
                    return Err(format!(
                        "'{key}' jumped {step:.1} > {max_step} between samples"
                    ));
                }
            }
            Ok(())
        }
        ValueCheck::Path {
            separator,
            min_segments,
        } => {
            for v in values {
                let LogicalValue::Text(t) = v else {
                    return Err(format!("'{key}' is not text"));
                };
                let segs: Vec<&str> = t.split(separator.as_str()).collect();
                let ok = segs.len() >= *min_segments as usize
                    && segs.iter().all(|s| {
                        !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    });
                if !ok {
                    return Err(format!("'{key}' read {t:?}, not a path"));
                }
            }
            Ok(())
        }
    }
}

/// `sqrt` without `std`: Newton iterations, exact enough for a step threshold.
fn libm_sqrt(x: f64) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return if x == 0.0 { 0.0 } else { f64::INFINITY };
    }
    let mut r = if x > 1.0 { x / 2.0 } else { 1.0 };
    for _ in 0..64 {
        r = 0.5 * (r + x / r);
    }
    r
}

/// Judges `samples` of `profile` against `policy`.
pub fn judge(
    policy: &MemoryCarryPolicy,
    profile: &MemoryPlaneProfile,
    samples: &[MemoryPlaneReadReport],
) -> MemoryCarryVerdict {
    if samples.len() < policy.samples as usize {
        return hold(format!(
            "{} of {} samples taken",
            samples.len(),
            policy.samples
        ));
    }
    let mut carried = Vec::new();
    // Only bindings the evaluator reads (Candidate, Verified) are judged; it refuses the rest
    // (Unbound, Provisional, RolledBack) on every build, so they can neither carry nor block.
    for (key, spec) in &profile.bindings {
        if !matches!(
            spec.status,
            BindingStatus::Candidate | BindingStatus::Verified
        ) {
            continue;
        }
        let key = key.as_str();
        let Some(checks) = policy.checks.get(key) else {
            return hold(format!("binding '{key}' has no carry check"));
        };
        let mut values = Vec::new();
        for (i, s) in samples.iter().enumerate() {
            if let Some(why) = s.refusals.get(key) {
                return hold(format!("'{key}' refused in sample {i}: {why}"));
            }
            match s.observations.iter().find(|o| o.key.as_str() == key) {
                Some(o) => values.push(&o.value),
                None => return hold(format!("'{key}' missing from sample {i}")),
            }
        }
        for c in checks {
            if let Err(e) = check_one(key, c, &values) {
                return hold(e);
            }
        }
        carried.push(key.to_string());
    }
    if carried.is_empty() {
        return hold("no Candidate or Verified binding to carry".into());
    }
    MemoryCarryVerdict::Carry { carried }
}

/// Durable record that a build was admitted for read-only memory telemetry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryAdmission {
    /// Always 1.
    pub schema_version: u32,
    /// Always `memory_read`: no hooks, writes or input.
    pub scope: String,
    /// Executable digest admitted.
    pub observed_sha256: String,
    /// The profile's pinned build before rebasing.
    pub carried_from: String,
    /// Bindings that passed.
    pub carried: Vec<String>,
    /// Samples judged.
    pub samples: u32,
    /// Root RVAs moved by the search, old to new (`0x...` hex). Empty when the shipped chains held.
    #[serde(default)]
    pub root_moves: BTreeMap<String, String>,
}

impl MemoryAdmission {
    /// Builds a record from a carry verdict; `None` for a hold.
    pub fn from_verdict(
        profile: &MemoryPlaneProfile,
        observed_sha256: &str,
        samples: u32,
        verdict: &MemoryCarryVerdict,
    ) -> Option<Self> {
        let MemoryCarryVerdict::Carry { carried } = verdict else {
            return None;
        };
        Some(Self {
            schema_version: 1,
            scope: "memory_read".to_string(),
            observed_sha256: observed_sha256.to_string(),
            carried_from: profile.pinned_build_fingerprint.clone(),
            carried: carried.clone(),
            samples,
            root_moves: BTreeMap::new(),
        })
    }

    /// Applies this record's root moves to `profile`.
    pub fn apply(&self, profile: &MemoryPlaneProfile) -> Result<MemoryPlaneProfile, String> {
        let hex = |s: &str| {
            u64::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| format!("{s}: {e}"))
        };
        let mut out = profile.clone();
        for (old, new) in &self.root_moves {
            out = move_root(&out, hex(old)?, hex(new)?);
        }
        Ok(out)
    }

    /// True when `raw` is a well-formed record admitting `observed_sha256`.
    pub fn admits(raw: &str, observed_sha256: &str) -> bool {
        serde_json::from_str::<Self>(raw).is_ok_and(|a| {
            a.schema_version == 1
                && a.scope == "memory_read"
                && a.observed_sha256 == observed_sha256
                && observed_sha256.len() == 64
                && observed_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logical_contract::{AttachmentPlane, LogicalKey, Observation};

    const OLD: &str = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";
    const NEW: &str = "10cf58951f433528657fbbdf4f4b3a172e8dbd6c0b3e1d1f9c15364e1bab0ac4";

    fn profile() -> MemoryPlaneProfile {
        // The shipped chains are Unbound until a stable path is found; the tests judge them
        // as if pose and yaw were Candidate, keeping the zone chain Unbound.
        let raw = include_str!("../../../games/w101/memory-bindings.json");
        let mut profile = MemoryPlaneProfile::from_json(raw).expect("w101 profile");
        for (key, spec) in profile.bindings.iter_mut() {
            if key.as_str().starts_with("world.player.") {
                spec.status = BindingStatus::Candidate;
            }
        }
        profile
    }

    fn policy() -> MemoryCarryPolicy {
        MemoryCarryPolicy::from_json(include_str!("../../../games/w101/memory-carry.json"))
            .expect("w101 memory-carry")
    }

    fn obs(key: &str, value: LogicalValue) -> Observation {
        Observation {
            key: LogicalKey::new(key).unwrap(),
            value,
            timestamp_ns: 1,
            plane: AttachmentPlane::Process,
            source: "test".into(),
            epoch_generation: 1,
        }
    }

    fn sample(x: f64, zone: &str) -> MemoryPlaneReadReport {
        MemoryPlaneReadReport {
            observations: alloc::vec![
                obs("world.player.pose_xyz", LogicalValue::Vec3([x, 20.0, -5.0])),
                obs("world.player.yaw_rad", LogicalValue::Float(1.0)),
                obs("world.zone.path", LogicalValue::Text(zone.into())),
            ],
            refusals: BTreeMap::new(),
        }
    }

    fn run(f: impl Fn(u32) -> MemoryPlaneReadReport) -> MemoryCarryVerdict {
        let p = policy();
        let samples: Vec<_> = (0..p.samples).map(f).collect();
        judge(&p, &profile(), &samples)
    }

    #[test]
    fn coherent_samples_carry_every_w101_binding() {
        let v = run(|i| sample(100.0 + i as f64 * 5.0, "WizardCity/WC_Hub"));
        let MemoryCarryVerdict::Carry { carried } = &v else {
            panic!("{v:?}")
        };
        let bound = profile()
            .bindings
            .values()
            .filter(|b| matches!(b.status, BindingStatus::Candidate | BindingStatus::Verified))
            .count();
        assert!(bound > 0);
        assert_eq!(carried.len(), bound);
        let admission = MemoryAdmission::from_verdict(&profile(), NEW, 10, &v).unwrap();
        let raw = serde_json::to_string(&admission).unwrap();
        assert!(MemoryAdmission::admits(&raw, NEW));
        assert!(!MemoryAdmission::admits(&raw, OLD));
    }

    #[test]
    fn moved_offsets_hold() {
        // An Unbound binding (the zone chain) is never read, so its value cannot block.
        assert!(matches!(
            run(|i| sample(100.0 + i as f64, "\u{1}\u{2}junk")),
            MemoryCarryVerdict::Carry { .. }
        ));
        // A zeroed block where the pose was.
        let zeroed = |_| {
            let mut s = sample(0.0, "WizardCity/WC_Hub");
            s.observations[0].value = LogicalValue::Vec3([0.0; 3]);
            s
        };
        assert!(matches!(run(zeroed), MemoryCarryVerdict::Hold { .. }));
        // Pose that jumps like an unrelated float.
        assert!(matches!(
            run(|i| sample(if i % 2 == 0 { 1.0e5 } else { -1.0e5 }, "WizardCity/WC_Hub")),
            MemoryCarryVerdict::Hold { .. }
        ));
        // A refusal in any sample.
        assert!(matches!(
            run(|i| {
                let mut s = sample(100.0, "WizardCity/WC_Hub");
                if i == 3 {
                    s.refusals
                        .insert("world.player.pose_xyz".into(), "unreadable".into());
                    s.observations
                        .retain(|o| o.key.as_str() != "world.player.pose_xyz");
                }
                s
            }),
            MemoryCarryVerdict::Hold { .. }
        ));
        // Too few samples, and an unchecked binding.
        assert!(matches!(
            judge(&policy(), &profile(), &[sample(1.0, "A/B")]),
            MemoryCarryVerdict::Hold { .. }
        ));
        let mut partial = policy();
        partial.checks.remove("world.player.yaw_rad");
        let samples: Vec<_> = (0..partial.samples).map(|_| sample(1.0, "A/B")).collect();
        assert!(matches!(
            judge(&partial, &profile(), &samples),
            MemoryCarryVerdict::Hold { .. }
        ));
    }

    #[test]
    fn rebase_keeps_the_edition_prefix_and_bad_policies_fail() {
        let rebased = rebase_profile(&profile(), NEW);
        assert_eq!(
            rebased.pinned_build_fingerprint,
            format!("w101-sha256:{NEW}")
        );
        assert_eq!(rebased.expected_exe_sha256().unwrap(), NEW);
        let root = *roots(&rebased).unwrap().iter().next().unwrap();
        let moved = move_root(&rebased, root, root + 0x40);
        assert_eq!(
            roots(&moved).unwrap().into_iter().collect::<Vec<_>>(),
            vec![root + 0x40]
        );
        let mut rec = MemoryAdmission::from_verdict(
            &rebased,
            NEW,
            10,
            &MemoryCarryVerdict::Carry { carried: vec![] },
        )
        .unwrap();
        rec.root_moves
            .insert(format!("0x{root:08X}"), format!("0x{:08X}", root + 0x40));
        assert_eq!(rec.apply(&rebased).unwrap(), moved);
        for bad in [
            r#"{"schema_version":1,"samples":1,"interval_ms":200,"checks":{}}"#,
            r#"{"schema_version":1,"samples":5,"interval_ms":200,"checks":{"a.b":[]}}"#,
            r#"{"schema_version":1,"samples":5,"interval_ms":200,"checks":{"a.b":[{"kind":"continuous","max_step":0}]}}"#,
        ] {
            assert!(MemoryCarryPolicy::from_json(bad).is_err(), "{bad}");
        }
    }
}
