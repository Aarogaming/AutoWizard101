//! Host side of [`maelstrom_core::memory_carry`]: samples a pack's memory bindings on the live
//! client through an injected read-only sampler, judges them, and on a carry writes a
//! read-only memory admission under the host's data directory.
//!
//! Why it exists: after a game update the memory bindings keep their old build pin and the memory
//! reader refuses the new build. The owner (2026-12-11) wants a live check instead of a
//! decompile: if every binding still decodes coherently, the bindings carry over.
//!
//! Boundaries:
//! - Runs only on a build whose screen is already trusted: the manifest pin, or a screen
//!   admission from [`crate::screen_carry_host`]. Otherwise it refuses before sampling.
//! - The sampler is supplied by the entrypoint and must be read-only (`ReadProcessMemory` with
//!   `PROCESS_VM_READ`); this module never opens a process, hooks, writes or dispatches input.
//! - Writes only `<data-dir>/build-admissions/<sha>.memory.json`; a hold writes nothing.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use maelstrom_core::memory_carry::{
    judge, rebase_profile, MemoryAdmission, MemoryCarryPolicy, MemoryCarryVerdict,
};
use maelstrom_core::memory_plane::{MemoryPlaneProfile, MemoryPlaneReadReport};
use std::path::{Path, PathBuf};

/// Memory carry-over for a running client.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.build.memory-carry",
        inputs: &["pack-workspace", "read-only-memory-sampler"],
        outputs: &["memory-admission"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.build.memory-carry", "platform.build.screen-carry"],
};

/// Pack policy file name.
pub const POLICY_FILE: &str = "memory-carry.json";

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("read {}: {e}", p.display()))
}

/// Where a build's memory admission lives.
pub fn admission_path(data_root: &Path, observed_sha256: &str) -> PathBuf {
    data_root
        .join("build-admissions")
        .join(format!("{observed_sha256}.memory.json"))
}

/// True when a stored, well-formed memory admission covers `observed_sha256`.
pub fn memory_admitted(data_root: &Path, observed_sha256: &str) -> bool {
    std::fs::read_to_string(admission_path(data_root, observed_sha256))
        .is_ok_and(|raw| MemoryAdmission::admits(&raw, observed_sha256))
}

/// The pack's memory profile usable on `observed_sha256`: as shipped when its pin matches,
/// rebased (and root-moved) when a memory admission covers the build, otherwise `None`.
pub fn carried_profile(
    ws_dir: &Path,
    data_root: &Path,
    observed_sha256: &str,
) -> Result<Option<MemoryPlaneProfile>, String> {
    let profile = MemoryPlaneProfile::from_json(&read(&ws_dir.join("memory-bindings.json"))?)?;
    if profile
        .expected_exe_sha256()?
        .eq_ignore_ascii_case(observed_sha256)
    {
        return Ok(Some(profile));
    }
    let Ok(raw) = std::fs::read_to_string(admission_path(data_root, observed_sha256)) else {
        return Ok(None);
    };
    if !MemoryAdmission::admits(&raw, observed_sha256) {
        return Ok(None);
    }
    let record: MemoryAdmission = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    record
        .apply(&rebase_profile(&profile, observed_sha256))
        .map(Some)
}

/// Most prefilter survivors worth full sampling; more means the checks cannot tell slots apart.
const MAX_ROOT_SURVIVORS: usize = 8;

fn run_samples(
    policy: &MemoryCarryPolicy,
    profile: &MemoryPlaneProfile,
    sample: &mut impl FnMut(&MemoryPlaneProfile) -> Result<MemoryPlaneReadReport, String>,
    pause: &mut impl FnMut(u32),
) -> Result<(Vec<MemoryPlaneReadReport>, MemoryCarryVerdict), String> {
    let mut samples = Vec::new();
    for i in 0..policy.samples {
        if i > 0 {
            pause(policy.interval_ms);
        }
        samples.push(sample(profile)?);
    }
    let verdict = judge(policy, profile, &samples);
    Ok((samples, verdict))
}

/// Samples, judges and (on a carry with a `data_root`) records an admission.
///
/// `manifest_pin` is the pack manifest's executable digest; `image_size` bounds the root
/// search inside the main module; `sample` evaluates the given profile once on the live
/// client; `pause` waits `interval_ms` between samples.
///
/// When the shipped chains hold and the policy allows a root search, every 8-byte slot within
/// `root_search_bytes` of the single shipped root is tried with one sample; survivors get the
/// full sampled judgement, and only a single carrying slot is admitted (as a root move).
pub fn carry_memory(
    ws_dir: &Path,
    data_root: Option<&Path>,
    observed_sha256: &str,
    manifest_pin: &str,
    image_size: u64,
    mut sample: impl FnMut(&MemoryPlaneProfile) -> Result<MemoryPlaneReadReport, String>,
    mut pause: impl FnMut(u32),
) -> Result<serde_json::Value, String> {
    let screen_trusted = manifest_pin.eq_ignore_ascii_case(observed_sha256)
        || data_root.is_some_and(|r| crate::screen_carry_host::screen_admitted(r, observed_sha256));
    if !screen_trusted {
        return Err(format!(
            "build {observed_sha256} is neither the pack pin nor screen-admitted; memory carry waits for the screen"
        ));
    }
    let policy = MemoryCarryPolicy::from_json(&read(&ws_dir.join(POLICY_FILE))?)?;
    let profile = MemoryPlaneProfile::from_json(&read(&ws_dir.join("memory-bindings.json"))?)?;
    let rebased = rebase_profile(&profile, observed_sha256);
    let (mut samples, mut verdict) = run_samples(&policy, &rebased, &mut sample, &mut pause)?;
    let mut root_moves = std::collections::BTreeMap::new();
    let mut search = serde_json::Value::Null;
    let roots = maelstrom_core::memory_carry::roots(&rebased)?;
    if matches!(verdict, MemoryCarryVerdict::Hold { .. })
        && policy.root_search_bytes > 0
        && roots.len() == 1
    {
        // INFALLIBLE: roots.len() == 1 was checked above.
        let old = *roots.iter().next().expect("one root");
        let mut quick = policy.clone();
        quick.samples = 1;
        let lo = old.saturating_sub(policy.root_search_bytes);
        let hi = old
            .saturating_add(policy.root_search_bytes)
            .min(image_size.saturating_sub(8));
        let mut tried = 0u64;
        let mut survivors = Vec::new();
        let mut slot = lo - lo % 8;
        while slot <= hi {
            if slot != old {
                tried += 1;
                let candidate = maelstrom_core::memory_carry::move_root(&rebased, old, slot);
                if let Ok(one) = sample(&candidate) {
                    if matches!(
                        judge(&quick, &candidate, std::slice::from_ref(&one)),
                        MemoryCarryVerdict::Carry { .. }
                    ) {
                        survivors.push(slot);
                    }
                }
            }
            slot += 8;
        }
        let mut carried_slots = Vec::new();
        if survivors.len() <= MAX_ROOT_SURVIVORS {
            for &slot in &survivors {
                let candidate = maelstrom_core::memory_carry::move_root(&rebased, old, slot);
                let (s, v) = run_samples(&policy, &candidate, &mut sample, &mut pause)?;
                if matches!(v, MemoryCarryVerdict::Carry { .. }) {
                    carried_slots.push((slot, s, v));
                }
            }
        }
        search = serde_json::json!({
            "old_root": format!("0x{old:08X}"),
            "slots_tried": tried,
            "prefilter_survivors": survivors.iter().map(|s| format!("0x{s:08X}")).collect::<Vec<_>>(),
            "carried_slots": carried_slots.iter().map(|(s, _, _)| format!("0x{s:08X}")).collect::<Vec<_>>(),
        });
        if carried_slots.len() == 1 {
            // INFALLIBLE: exactly one element was checked.
            let (slot, s, v) = carried_slots.pop().expect("one slot");
            root_moves.insert(format!("0x{old:08X}"), format!("0x{slot:08X}"));
            samples = s;
            verdict = v;
        } else if !survivors.is_empty() || !carried_slots.is_empty() {
            verdict = MemoryCarryVerdict::Hold {
                reason: format!(
                    "root search found {} prefilter survivors and {} carrying slots; exactly one is required",
                    survivors.len(),
                    carried_slots.len()
                ),
            };
        }
    }
    let mut written = None;
    if let (Some(root), Some(mut record)) = (
        data_root,
        MemoryAdmission::from_verdict(&profile, observed_sha256, policy.samples, &verdict),
    ) {
        record.root_moves = root_moves;
        let path = admission_path(root, observed_sha256);
        let dir = path.parent().ok_or("admission path has no parent")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("rename {}: {e}", path.display()))?;
        written = Some(path.display().to_string());
    }
    // Last sample's values, so a reviewer can see what "aligned" meant.
    let last: serde_json::Map<String, serde_json::Value> = samples
        .last()
        .map(|s| {
            s.observations
                .iter()
                .map(|o| {
                    (
                        o.key.as_str().to_string(),
                        serde_json::to_value(&o.value).unwrap_or(serde_json::Value::Null),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(serde_json::json!({
        "ok": matches!(verdict, MemoryCarryVerdict::Carry { .. }),
        "observed_sha256": observed_sha256,
        "carried_from": profile.pinned_build_fingerprint,
        "verdict": verdict,
        "root_search": search,
        "last_sample": last,
        "admission": written,
        "scope": "memory_read",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::logical_contract::{
        AttachmentPlane, LogicalKey, LogicalValue, Observation,
    };

    const PIN: &str = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";
    /// A build that is not the shipped profile pin, so carrying exercises the rebase.
    const NEW: &str = "5e5e58951f433528657fbbdf4f4b3a172e8dbd6c0b3e1d1f9c15364e1bab0ac4";

    fn ws(tmp: &Path) -> PathBuf {
        let ws = tmp.join("w101");
        std::fs::create_dir_all(&ws).unwrap();
        let games = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/w101");
        std::fs::copy(games.join(POLICY_FILE), ws.join(POLICY_FILE)).unwrap();
        // The shipped player chains are Unbound until a stable path is found; judge them as
        // Candidate here so the carry logic, not the pack's current status, is under test.
        let bindings = std::fs::read_to_string(games.join("memory-bindings.json")).unwrap();
        let mut doc: serde_json::Value = serde_json::from_str(&bindings).unwrap();
        for key in ["world.player.pose_xyz", "world.player.yaw_rad"] {
            doc["bindings"][key]["status"] = "Candidate".into();
        }
        std::fs::write(ws.join("memory-bindings.json"), doc.to_string()).unwrap();
        ws
    }

    fn good(profile: &MemoryPlaneProfile) -> Result<MemoryPlaneReadReport, String> {
        assert_eq!(
            profile.expected_exe_sha256().unwrap(),
            NEW,
            "sampler sees the rebased pin"
        );
        let o = |k: &str, v| Observation {
            key: LogicalKey::new(k).unwrap(),
            value: v,
            timestamp_ns: 1,
            plane: AttachmentPlane::Process,
            source: "test".into(),
            epoch_generation: 1,
        };
        Ok(MemoryPlaneReadReport {
            observations: vec![
                o(
                    "world.player.pose_xyz",
                    LogicalValue::Vec3([10.0, 2.0, 3.0]),
                ),
                o("world.player.yaw_rad", LogicalValue::Float(0.5)),
                o(
                    "world.zone.path",
                    LogicalValue::Text("WizardCity/WC_Hub".into()),
                ),
            ],
            refusals: Default::default(),
        })
    }

    #[test]
    fn carries_only_after_the_screen_and_records_a_rebased_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = ws(tmp.path());
        let data = tmp.path().join("data");
        // Screen not trusted: refuse before sampling.
        let err = carry_memory(
            &ws,
            Some(&data),
            NEW,
            PIN,
            0x0400_0000,
            |_| panic!("sampled"),
            |_| {},
        );
        assert!(err.is_err());
        assert_eq!(carried_profile(&ws, &data, NEW).unwrap(), None);

        // Manifest pin equals the observed build: screen trusted, memory carries.
        let mut pauses = 0;
        let out = carry_memory(&ws, Some(&data), NEW, NEW, 0x0400_0000, good, |_| {
            pauses += 1
        })
        .unwrap();
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(pauses, 9);
        assert!(memory_admitted(&data, NEW));
        let carried = carried_profile(&ws, &data, NEW).unwrap().unwrap();
        assert_eq!(carried.expected_exe_sha256().unwrap(), NEW);

        // A zeroed pose holds and writes nothing for another build.
        let other = NEW.replace('1', "2");
        let bad = |p: &MemoryPlaneProfile| {
            let mut r = good(&rebase_profile(p, NEW))?;
            r.observations[0].value = LogicalValue::Vec3([0.0; 3]);
            Ok(r)
        };
        let out = carry_memory(&ws, Some(&data), &other, &other, 0x0400_0000, bad, |_| {}).unwrap();
        assert_eq!(out["ok"], false, "{out}");
        assert!(!memory_admitted(&data, &other));
    }

    #[test]
    fn a_moved_root_is_found_when_exactly_one_slot_carries() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = ws(tmp.path());
        let data = tmp.path().join("data");
        let shipped = MemoryPlaneProfile::from_json(
            &std::fs::read_to_string(ws.join("memory-bindings.json")).unwrap(),
        )
        .unwrap();
        let old = *maelstrom_core::memory_carry::roots(&shipped)
            .unwrap()
            .iter()
            .next()
            .unwrap();
        let refused = || {
            let mut r = MemoryPlaneReadReport {
                observations: vec![],
                refusals: Default::default(),
            };
            for k in shipped.bindings.keys() {
                r.refusals
                    .insert(k.as_str().to_string(), "non-canonical".into());
            }
            Ok(r)
        };
        // Only the slot 0x100 past the shipped root leads to the player.
        let moved = |p: &MemoryPlaneProfile| {
            if maelstrom_core::memory_carry::roots(p)
                .unwrap()
                .contains(&(old + 0x100))
            {
                good(&rebase_profile(p, NEW))
            } else {
                refused()
            }
        };
        let out = carry_memory(&ws, Some(&data), NEW, NEW, 0x0400_0000, moved, |_| {}).unwrap();
        assert_eq!(out["ok"], true, "{out}");
        let carried = carried_profile(&ws, &data, NEW).unwrap().unwrap();
        assert!(maelstrom_core::memory_carry::roots(&carried)
            .unwrap()
            .contains(&(old + 0x100)));

        // Two slots that both carry are ambiguous: hold, write nothing.
        let other = NEW.replace('c', "d");
        let twin = |p: &MemoryPlaneProfile| {
            let r = maelstrom_core::memory_carry::roots(p).unwrap();
            if r.contains(&(old + 0x100)) || r.contains(&(old - 0x100)) {
                good(&rebase_profile(p, NEW))
            } else {
                refused()
            }
        };
        let out =
            carry_memory(&ws, Some(&data), &other, &other, 0x0400_0000, twin, |_| {}).unwrap();
        assert_eq!(out["ok"], false, "{out}");
        assert!(!memory_admitted(&data, &other));
    }
}
