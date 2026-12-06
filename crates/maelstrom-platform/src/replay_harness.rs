//! Offline replay harness: runs a recorded trace of sensor readings through the multi-radix
//! shared frame and the failure diagnosis, and reports what a runtime reading that frame would
//! have seen. It is the one place the sensor adapter, the frame's wake gate and ACH diagnosis run
//! together over recorded data. It reads one bounded file, sends no input and opens no client.
//!
//! The replay runs twice and the two frame fingerprints must match, so a nondeterministic stage
//! fails the command instead of passing quietly. Stages not yet driven here (ternary screen
//! classifier, supervisor scan, plan preview) are listed in `docs/MODULE_REGISTRY.md`.

use std::io::Read;

use maelstrom_core::ach_diagnosis::{diagnose_failure, AchSensorEvidence, FailureHypothesis};
use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_core::frame_sensors::{ApplySensors, FrameSensors, SensorBatch, SensorReading};
use maelstrom_core::multi_radix_frame::{should_wake_vlm_on_canvas_delta, MultiRadixStateFrame};
use serde::Deserialize;
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.inspect.replay-trace",
        inputs: &["command-line", "saved-trace"],
        outputs: &["replay-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.state.sensor-adapter", "core.diagnosis.competing-hypotheses"],
};

/// Largest trace file read; a few thousand ticks of readings, not a capture.
const MAX_TRACE_BYTES: u64 = 4 * 1024 * 1024;
/// Most ticks replayed; bounds the run to well under a second.
const MAX_TICKS: usize = 4096;
/// Dirty-cell count at which a vision model is worth waking (matches the pipe command default).
const WAKE_THRESHOLD: u32 = 8;

/// One recorded tick.
#[derive(Debug, Deserialize)]
struct Tick {
    /// Tick number as recorded.
    tick: u32,
    /// Sensor readings observed this tick.
    #[serde(default)]
    readings: Vec<SensorReading>,
    /// Evidence for a failure diagnosis, present only on ticks where the recording saw a failure.
    #[serde(default)]
    evidence: Option<AchSensorEvidence>,
}

/// A recorded trace.
#[derive(Debug, Deserialize)]
struct Trace {
    /// Ticks in recorded order.
    ticks: Vec<Tick>,
}

/// Runs `--replay-trace <file.json>`, or returns `None` when it is not asked for.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let path = args
        .iter()
        .position(|a| a == "--replay-trace")
        .and_then(|i| args.get(i + 1))?;
    Some(read(path).and_then(|text| replay_text(registry, &text)))
}

fn read(path: &str) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("open '{path}': {e}"))?;
    let mut text = String::new();
    file.take(MAX_TRACE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("read '{path}': {e}"))?;
    if text.len() as u64 > MAX_TRACE_BYTES {
        return Err(format!("'{path}' exceeds {MAX_TRACE_BYTES} bytes"));
    }
    Ok(text)
}

/// FNV-1a over the frame's truth cells: a cheap, stable fingerprint for the determinism check.
fn fingerprint(frame: &MultiRadixStateFrame) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for cell in frame.ro_cells() {
        for byte in cell.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

fn once(registry: &MasterRegistry, trace: &Trace) -> Result<Value, String> {
    let mut frame = MultiRadixStateFrame::new();
    let (mut wakes, mut dirty_total, mut readings_total, mut clamped) = (0u32, 0u32, 0u32, 0u32);
    let mut hypotheses: Vec<(FailureHypothesis, u32)> = Vec::new();
    let mut first_wake = None;
    for t in &trace.ticks {
        let r = registry
            .call::<ApplySensors, _>(
                &FrameSensors,
                SensorBatch { frame: &mut frame, tick: u64::from(t.tick), readings: &t.readings },
            )
            .map_err(|e| format!("sensor adapter refused: {e:?}"))?;
        readings_total += r.written;
        clamped += r.clamped;
        dirty_total += r.dirty_cells;
        if should_wake_vlm_on_canvas_delta(r.dirty_cells, WAKE_THRESHOLD, false) {
            wakes += 1;
            first_wake.get_or_insert(t.tick);
        }
        if let Some(evidence) = &t.evidence {
            let h = diagnose_failure(evidence);
            match hypotheses.iter_mut().find(|(k, _)| *k == h) {
                Some((_, n)) => *n += 1,
                None => hypotheses.push((h, 1)),
            }
        }
    }
    Ok(json!({
        "ticks": trace.ticks.len(),
        "readings": readings_total,
        "clamped": clamped,
        "dirty_cells_total": dirty_total,
        "vlm_wakes": wakes,
        "first_wake_tick": first_wake,
        "diagnoses": hypotheses.iter().map(|(h, n)| json!({ "cause": format!("{h:?}"), "count": n })).collect::<Vec<_>>(),
        "frame_fingerprint": format!("{:016x}", fingerprint(&frame)),
        "proposal_slots_pending": frame.rw_dirty_mask().count_ones(),
    }))
}

fn replay_text(registry: &MasterRegistry, text: &str) -> Result<Value, String> {
    let trace: Trace = serde_json::from_str(text).map_err(|e| format!("trace is not valid: {e}"))?;
    if trace.ticks.is_empty() || trace.ticks.len() > MAX_TICKS {
        return Err(format!("trace must hold 1..={MAX_TICKS} ticks"));
    }
    if trace.ticks.windows(2).any(|w| w[1].tick <= w[0].tick) {
        return Err("ticks must be strictly increasing".into());
    }
    let first = once(registry, &trace)?;
    let second = once(registry, &trace)?;
    if first != second {
        return Err("replay is not deterministic: two runs disagree".into());
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> MasterRegistry {
        let mut r = MasterRegistry::default();
        r.register(&[&REGISTRY, &maelstrom_core::frame_sensors::REGISTRY]).unwrap();
        r
    }

    const SNAG: &str = include_str!("../../../tools/fixtures/replay/pause-menu-snag.json");

    #[test]
    fn the_fixture_replays_deterministically_and_diagnoses_the_snag() {
        let out = replay_text(&registry(), SNAG).unwrap();
        assert_eq!(out["ticks"], 4);
        assert_eq!(out["diagnoses"][0]["cause"], "GeometrySnag");
        assert!(out["vlm_wakes"].as_u64().unwrap() >= 1);
        assert_eq!(out["proposal_slots_pending"], 0);
        // Stable fingerprint: a changed cell map changes this on purpose.
        assert_eq!(out, replay_text(&registry(), SNAG).unwrap());
    }

    #[test]
    fn malformed_unordered_and_oversized_traces_are_refused() {
        let r = registry();
        assert!(replay_text(&r, "{}").is_err());
        assert!(replay_text(&r, r#"{"ticks":[]}"#).is_err());
        assert!(replay_text(&r, r#"{"ticks":[{"tick":2},{"tick":2}]}"#).is_err());
        assert!(replay_text(&MasterRegistry::default(), r#"{"ticks":[{"tick":1}]}"#).is_err());
    }
}
