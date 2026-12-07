//! Offline command that fills the multi-radix shared frame from sensor readings and reports what
//! a runtime or model reading that frame would see. Answers through the data service's registry,
//! so withdrawing the adapter refuses the command. Reads no file and sends no input.

use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_core::frame_sensors::{
    changed_cells, ApplySensors, FrameSensors, SensorBatch, SensorReading,
};
use maelstrom_core::multi_radix_frame::{
    should_wake_vlm_on_canvas_delta, MultiRadixCodec, MultiRadixStateFrame,
};
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.inspect.sensor-frame",
        inputs: &["command-line"],
        outputs: &["frame-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.state.sensor-adapter", "core.state.shared-frame"],
};

/// Most readings accepted in one command; a hand-typed batch, not a stream.
const MAX_READINGS: usize = 256;
/// Dirty-cell count at which a vision model is worth waking, matching the pipe command's default.
const DEFAULT_WAKE_THRESHOLD: u32 = 8;

/// Runs `--frame-from-sensors '<json array>' [--tick N] [--wake-threshold N]`, or `None`.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let readings = flag("--frame-from-sensors")?;
    Some(report(
        registry,
        readings,
        flag("--tick"),
        flag("--wake-threshold"),
    ))
}

fn report(
    registry: &MasterRegistry,
    readings: &str,
    tick: Option<&str>,
    threshold: Option<&str>,
) -> Result<Value, String> {
    let readings: Vec<SensorReading> = serde_json::from_str(readings)
        .map_err(|e| format!("readings must be a JSON array: {e}"))?;
    if readings.len() > MAX_READINGS {
        return Err(format!("more than {MAX_READINGS} readings"));
    }
    let tick = tick
        .map(|t| {
            t.parse::<u32>()
                .map_err(|_| "--tick must be a u32".to_string())
        })
        .transpose()?
        .unwrap_or(1);
    let threshold = threshold
        .map(|t| {
            t.parse::<u32>()
                .map_err(|_| "--wake-threshold must be a u32".to_string())
        })
        .transpose()?
        .unwrap_or(DEFAULT_WAKE_THRESHOLD);
    let mut frame = MultiRadixStateFrame::new();
    let outcome = registry
        .call::<ApplySensors, _>(
            &FrameSensors,
            SensorBatch {
                frame: &mut frame,
                tick: u64::from(tick),
                readings: &readings,
            },
        )
        .map_err(|e| format!("sensor adapter refused: {e:?}"))?;
    let mut b36 = [0u8; 7];
    let tick_id = MultiRadixCodec::encode_base36_u32(tick, &mut b36).to_string();
    Ok(json!({
        "tick": tick,
        "tick_base36": tick_id,
        "written": outcome.written,
        "clamped": outcome.clamped,
        "dirty_cells": outcome.dirty_cells,
        "changed": changed_cells(&frame),
        "wake_vlm": should_wake_vlm_on_canvas_delta(outcome.dirty_cells, threshold, false),
        "proposal_slots_pending": frame.rw_dirty_mask().count_ones(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> MasterRegistry {
        let mut r = MasterRegistry::default();
        r.register(&[&REGISTRY, &maelstrom_core::frame_sensors::REGISTRY])
            .unwrap();
        r
    }

    #[test]
    fn readings_fill_the_frame_and_wake_the_vlm_past_the_threshold() {
        let json = r#"[{"sensor":"heading","degrees":95},{"sensor":"flow","class":1}]"#;
        let out = report(&registry(), json, Some("7"), Some("2")).unwrap();
        assert_eq!(out["dirty_cells"], 2);
        assert_eq!(out["tick_base36"], "7");
        assert_eq!(out["wake_vlm"], true);
        assert_eq!(out["proposal_slots_pending"], 0);
        let quiet = report(&registry(), json, None, Some("9")).unwrap();
        assert_eq!(quiet["wake_vlm"], false);
    }

    #[test]
    fn bad_input_and_a_withdrawn_adapter_are_refused() {
        assert!(report(&registry(), "not json", None, None).is_err());
        assert!(report(&registry(), r#"[{"sensor":"nope"}]"#, None, None).is_err());
        assert!(report(&MasterRegistry::default(), "[]", None, None).is_err());
    }
}
