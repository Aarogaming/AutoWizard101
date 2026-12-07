//! Turns a saved autonomy replay session into a replay-harness trace, so the harness can run over
//! recorded frames and not only a hand-made fixture. Pure conversion over one bounded file: no
//! game access, no input.
//!
//! What a frame can honestly give the shared frame:
//! - `Budget`: the lower of the health and mana fractions, scaled to 0..=15; omitted when neither
//!   is known (an unknown stays unknown, never zero).
//! - `Heading`: the compass heading of the position change since the previous frame (degrees from
//!   the +x axis, counter-clockwise). The game's own axis convention is not verified here.
//! - `Flow`: a position-derived stand-in for motion (0 = position unchanged, 1 = changed,
//!   2 = unknown), not optical flow. It is named so in the report.
//!
//! The sessions checked into this repository are synthetic or ingested from logs with fabricated
//! positions and vitals (see `maelstrom_fallback::autonomy_replay`), so a trace from them is a
//! fixture, not an observation of live play. The report says so.

use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_fallback::autonomy_replay::AutonomyReplaySession;
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.inspect.trace-recorder",
        inputs: &["command-line", "saved-session"],
        outputs: &["replay-trace"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Most frames converted; matches the harness's own tick bound so every trace stays replayable.
const MAX_FRAMES: usize = 4096;
/// Largest session file read; sessions hold full host snapshots, so this is looser than a trace.
const MAX_SESSION_BYTES: u64 = 64 * 1024 * 1024;
/// Top of the base-16 budget field in `frame_sensors`.
const BUDGET_MAX: f64 = 15.0;

/// Runs `--record-trace <session.json> [--out <trace.json>]`, or returns `None`.
pub fn run(args: &[String], _registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let path = flag("--record-trace")?;
    Some(record(path, flag("--out")))
}

fn record(path: &str, out: Option<&str>) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("open '{path}': {e}"))?;
    if meta.len() > MAX_SESSION_BYTES {
        return Err(format!("'{path}' exceeds {MAX_SESSION_BYTES} bytes"));
    }
    let session =
        AutonomyReplaySession::from_file(path).map_err(|e| format!("read '{path}': {e}"))?;
    let trace = trace_from_session(&session)?;
    if let Some(out) = out {
        // create_new refuses to overwrite: a recorder must never clobber an existing trace.
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(out)
            .map_err(|e| format!("create '{out}': {e}"))?;
        file.write_all(
            serde_json::to_string_pretty(&trace)
                .map_err(|e| e.to_string())?
                .as_bytes(),
        )
        .map_err(|e| format!("write '{out}': {e}"))?;
    }
    Ok(json!({
        "session_id": session.session_id,
        "frames": session.frames.len(),
        "ticks": trace["ticks"].as_array().map_or(0, Vec::len),
        "written_to": out,
        "note": "synthetic or log-ingested positions and vitals are fixtures, not live observations",
        "trace": if out.is_some() { Value::Null } else { trace },
    }))
}

/// Converts a session into a harness trace; ticks are the frames' 1-based positions.
pub fn trace_from_session(session: &AutonomyReplaySession) -> Result<Value, String> {
    if session.frames.is_empty() || session.frames.len() > MAX_FRAMES {
        return Err(format!("session must hold 1..={MAX_FRAMES} frames"));
    }
    let mut ticks = Vec::with_capacity(session.frames.len());
    let mut previous: Option<[f64; 3]> = None;
    for (i, frame) in session.frames.iter().enumerate() {
        let s = &frame.state;
        let mut readings = Vec::new();
        let fraction = |cur: Option<i32>, max: Option<i32>| match (cur, max) {
            (Some(c), Some(m)) if m > 0 => Some((f64::from(c) / f64::from(m)).clamp(0.0, 1.0)),
            _ => None,
        };
        let level = [
            fraction(s.health_current, s.health_max),
            fraction(s.mana_current, s.mana_max),
        ]
        .into_iter()
        .flatten()
        .reduce(f64::min);
        if let Some(level) = level {
            readings
                .push(json!({ "sensor": "budget", "level": (level * BUDGET_MAX).round() as u8 }));
        }
        let class = match (s.position, previous) {
            (Some(now), Some(before)) => {
                let (dx, dy) = (now[0] - before[0], now[1] - before[1]);
                if dx != 0.0 || dy != 0.0 {
                    readings.push(json!({ "sensor": "heading", "degrees": dy.atan2(dx).to_degrees().rem_euclid(360.0) }));
                    1
                } else {
                    0
                }
            }
            (Some(_), None) => 0,
            (None, _) => 2,
        };
        readings.push(json!({ "sensor": "flow", "class": class }));
        previous = s.position.or(previous);
        ticks.push(json!({ "tick": i + 1, "readings": readings }));
    }
    Ok(json!({ "ticks": ticks, "flow_source": "position-derived, not optical" }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_fallback::autonomy_replay::ReplayFrame;
    use maelstrom_fallback::maelstrom_bridge::NativeHostState;

    fn frame(t: u64, position: Option<[f64; 3]>, health: Option<i32>) -> ReplayFrame {
        let mut state = NativeHostState::default();
        state.position = position;
        state.health_current = health;
        state.health_max = health.map(|_| 100);
        ReplayFrame::new(t, state, None)
    }

    fn session() -> AutonomyReplaySession {
        let mut s = AutonomyReplaySession::new("t");
        s.push_frame(frame(0, Some([0.0, 0.0, 0.0]), Some(100)));
        s.push_frame(frame(16, Some([0.0, 10.0, 0.0]), Some(50)));
        s.push_frame(frame(32, Some([0.0, 10.0, 0.0]), None));
        s.push_frame(frame(48, None, None));
        s
    }

    #[test]
    fn frames_become_budget_heading_and_position_derived_flow_readings() {
        let trace = trace_from_session(&session()).unwrap();
        let ticks = trace["ticks"].as_array().unwrap();
        assert_eq!(ticks.len(), 4);
        assert_eq!(
            ticks[0]["readings"][0],
            json!({ "sensor": "budget", "level": 15 })
        );
        // Moving +y is 90 degrees; health 50% is level 8 (7.5 rounds up).
        assert_eq!(
            ticks[1]["readings"][0],
            json!({ "sensor": "budget", "level": 8 })
        );
        assert_eq!(ticks[1]["readings"][1]["degrees"], 90.0);
        assert_eq!(
            ticks[1]["readings"][2],
            json!({ "sensor": "flow", "class": 1 })
        );
        // Same position, health unknown: still, and no budget reading (unknown is not zero).
        assert_eq!(
            ticks[2]["readings"],
            json!([{ "sensor": "flow", "class": 0 }])
        );
        assert_eq!(
            ticks[3]["readings"],
            json!([{ "sensor": "flow", "class": 2 }])
        );
    }

    #[test]
    fn a_recorded_trace_replays_through_the_harness() {
        let trace = trace_from_session(&session()).unwrap().to_string();
        let mut registry = MasterRegistry::default();
        registry
            .register(&[
                &crate::replay_harness::REGISTRY,
                &maelstrom_core::frame_sensors::REGISTRY,
                &crate::observed_control::REGISTRY,
            ])
            .unwrap();
        let out = crate::replay_harness::replay_text(&registry, &trace).unwrap();
        assert_eq!(out["ticks"], 4);
        assert_eq!(out["clamped"], 0);
    }

    #[test]
    fn empty_sessions_and_existing_output_files_are_refused() {
        assert!(trace_from_session(&AutonomyReplaySession::new("e")).is_err());
        let dir = std::env::temp_dir().join(format!("maelstrom-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, dst) = (dir.join("s.json"), dir.join("t.json"));
        session().to_file(&src).unwrap();
        let src = src.to_string_lossy().into_owned();
        let dst = dst.to_string_lossy().into_owned();
        assert!(record(&src, Some(&dst)).is_ok());
        assert!(
            record(&src, Some(&dst)).is_err(),
            "must not overwrite an existing trace"
        );
    }
}
