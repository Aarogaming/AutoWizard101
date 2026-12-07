//! Offline replay harness: runs a recorded trace of sensor readings through the multi-radix
//! shared frame, the screen classifier, the menu-control resolver and the failure diagnosis, and
//! reports what a runtime reading that frame would have seen. It is the one place these stages
//! run together over recorded data. It reads one bounded file, sends no input and opens no client.
//!
//! The replay runs twice and the two reports must match, so a nondeterministic stage fails the
//! command instead of passing quietly. Stages not yet driven here (supervisor scan, plan preview)
//! are listed in `docs/MAXIMIZE_PLAN_20261205.md`.

use std::io::Read;

use maelstrom_core::ach_diagnosis::{diagnose_failure, AchSensorEvidence, FailureHypothesis};
use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_core::frame_sensors::{ApplySensors, FrameSensors, SensorBatch, SensorReading};
use maelstrom_core::multi_radix_frame::{
    should_wake_vlm_on_canvas_delta, MultiRadixStateFrame, TernaryBitPlane64x64, Trit, GRID_SIDE,
};
use maelstrom_core::plc_watchdog_supervisor::{CardScanRequest, CardScanSupervisor};
use maelstrom_core::ternary_hdc::{encode_multimodal_frame, OnlineTernarySom, SomRouteVerdict};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::observed_control::{ControlQuery, ControlResolver, ResolveControl};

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
    calls: &[
        "core.state.sensor-adapter",
        "core.diagnosis.competing-hypotheses",
        "platform.vision.control-resolve",
        "core.plc.watchdog-supervise",
    ],
};

/// Largest trace file read; a few thousand ticks of readings, not a capture.
const MAX_TRACE_BYTES: u64 = 4 * 1024 * 1024;
/// Most ticks replayed; bounds the run to well under a second.
const MAX_TICKS: usize = 4096;
/// Dirty-cell count at which a vision model is worth waking (matches the pipe command default).
const WAKE_THRESHOLD: u32 = 8;
/// Cosine (permille) a frame must reach against a pinned screen to count as that screen. A starting
/// value for replay, not a measured threshold: on the fixture, an identical frame scores 1000 and a
/// paused one 644 (the bundle of four roles keeps most of the match even when one role changes), so
/// 600 would call a paused screen the patrol screen. Needs real recorded frames to tune.
const SCREEN_MIN_COSINE_PERMILLE: i32 = 800;
/// Pinned screens the 4x4 classifier can hold.
const MAX_PINNED_SCREENS: usize = 16;
/// First costmap row (navigation band, row 16 holds scalar facts); see `frame_sensors`.
const COSTMAP_FIRST_ROW: usize = 17;
/// Rows the costmap region spans.
const COSTMAP_ROWS: usize = 15;

/// A recorded menu observation: what a transcription said and where the controls were.
#[derive(Debug, Deserialize)]
struct Menu {
    /// Control labels with their client-pixel rectangles, as the recording saw them.
    controls: Vec<(String, [u32; 4])>,
    /// Client width and height.
    size: [u32; 2],
    /// Label the replay wants a click point for.
    want: String,
}

/// A recorded card scan: how long the card ran and what it could escalate to.
#[derive(Debug, Deserialize)]
struct Scan {
    /// Card the supervisor evaluates.
    card_id: String,
    /// Proper elapsed card duration in milliseconds, excluding loading pauses.
    elapsed_ms: u64,
    /// Recovery cards offered if the supervisor escalates.
    #[serde(default)]
    valid_next: Vec<String>,
}

/// Milliseconds one recorded tick stands for in supervisor time: 60 ticks per second, the
/// frame rate the kinetic bus targets, rounded down. Only the circuit breaker's cooldown reads it.
const MS_PER_TICK: u64 = 16;

/// One recorded tick.
#[derive(Debug, Deserialize)]
struct Tick {
    /// A card scan the supervisor evaluates this tick, using this tick's evidence if present.
    #[serde(default)]
    scan: Option<Scan>,
    /// Tick number as recorded.
    tick: u32,
    /// Sensor readings observed this tick.
    #[serde(default)]
    readings: Vec<SensorReading>,
    /// Evidence for a failure diagnosis, present only on ticks where the recording saw a failure.
    #[serde(default)]
    evidence: Option<AchSensorEvidence>,
    /// Name to pin the current frame under as a known screen (one-shot prototype).
    #[serde(default)]
    pin_screen: Option<String>,
    /// Ask the screen classifier which known screen the current frame is.
    #[serde(default)]
    classify_screen: bool,
    /// A recorded menu observation, resolved only if this tick wakes the vision model.
    #[serde(default)]
    menu: Option<Menu>,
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

/// FNV-1a over a run of truth cells: a cheap, stable fingerprint.
fn fingerprint(cells: &[u16]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for cell in cells {
        for byte in cell.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// Encodes the frame as one hypervector: hypervisor rows as the window signature, the costmap
/// region as the spatial plane, the audio cue cell as the audio role.
fn screen_hv(frame: &MultiRadixStateFrame) -> maelstrom_core::ternary_hdc::TernaryHv10k {
    let cells = frame.ro_cells();
    let mut plane = TernaryBitPlane64x64::default();
    for y in 0..COSTMAP_ROWS {
        for x in 0..GRID_SIDE {
            match cells[(COSTMAP_FIRST_ROW + y) * GRID_SIDE + x] {
                1 => plane.set(x, y, Trit::Pos),
                2 => plane.set(x, y, Trit::Neg),
                _ => {}
            }
        }
    }
    let window = fingerprint(&cells[..16 * GRID_SIDE]);
    let audio = u64::from(cells[32 * GRID_SIDE]);
    encode_multimodal_frame(window, &plane, audio, 0)
}

fn once(registry: &MasterRegistry, trace: &Trace) -> Result<Value, String> {
    let mut frame = MultiRadixStateFrame::new();
    let mut som = OnlineTernarySom::default();
    let mut pinned = 0usize;
    let (mut wakes, mut dirty_total, mut readings_total, mut clamped) = (0u32, 0u32, 0u32, 0u32);
    let mut hypotheses: Vec<(FailureHypothesis, u32)> = Vec::new();
    let mut first_wake = None;
    let (mut screens, mut clicks, mut scans) = (Vec::new(), Vec::new(), Vec::new());
    let mut supervisor = CardScanSupervisor::default();
    for t in &trace.ticks {
        let r = registry
            .call::<ApplySensors, _>(
                &FrameSensors,
                SensorBatch {
                    frame: &mut frame,
                    tick: u64::from(t.tick),
                    readings: &t.readings,
                },
            )
            .map_err(|e| format!("sensor adapter refused: {e:?}"))?;
        readings_total += r.written;
        clamped += r.clamped;
        dirty_total += r.dirty_cells;
        let woke = should_wake_vlm_on_canvas_delta(r.dirty_cells, WAKE_THRESHOLD, false);
        if woke {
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
        if let Some(name) = &t.pin_screen {
            if pinned >= MAX_PINNED_SCREENS {
                return Err(format!("more than {MAX_PINNED_SCREENS} pinned screens"));
            }
            som.pin_one_shot_prototype(pinned, screen_hv(&frame), name.clone());
            pinned += 1;
        }
        if t.classify_screen {
            let verdict = match som.classify_screen(&screen_hv(&frame), SCREEN_MIN_COSINE_PERMILLE)
            {
                SomRouteVerdict::MatchedDeck {
                    deck_id,
                    cosine_permille,
                    ..
                } => {
                    json!({ "tick": t.tick, "screen": deck_id, "cosine_permille": cosine_permille })
                }
                SomRouteVerdict::NovelScreenWakeVlm {
                    best_cosine_permille,
                    ..
                } => {
                    json!({ "tick": t.tick, "screen": null, "novel": true, "best_cosine_permille": best_cosine_permille })
                }
            };
            screens.push(verdict);
        }
        if let Some(scan) = &t.scan {
            let tags = BTreeMap::new();
            let eval = supervisor.evaluate_card_scan(CardScanRequest {
                card_id: &scan.card_id,
                rungs: &[],
                input_tags: &tags,
                delta_time_ms: MS_PER_TICK as f64,
                proper_elapsed_ms: scan.elapsed_ms,
                now_ms: u64::from(t.tick) * MS_PER_TICK,
                supervisor_paused: false,
                hard_stop_or_takeover: false,
                ach_evidence: t.evidence.unwrap_or_default(),
                valid_next_card_ids: scan.valid_next.clone(),
            });
            scans.push(json!({
                "tick": t.tick,
                "card": scan.card_id,
                "committed": eval.committed_cycle.is_ok(),
                "watchdog": format!("{:?}", eval.watchdog_verdict),
                "breaker": format!("{:?}", eval.breaker_state),
                "escalated": eval.callout.is_some(),
            }));
        }
        // A recorded menu is only resolved on a tick that woke the vision model, the same
        // condition the live path would use to ask a model for it.
        if let (true, Some(menu)) = (woke, &t.menu) {
            let borrowed: Vec<(&str, [u32; 4])> = menu
                .controls
                .iter()
                .map(|(l, b)| (l.as_str(), *b))
                .collect();
            let point = registry
                .call::<ResolveControl, _>(
                    &ControlResolver,
                    ControlQuery {
                        controls: &borrowed,
                        size: menu.size,
                        label: &menu.want,
                    },
                )
                .map_err(|e| format!("control resolution refused: {e:?}"))?;
            clicks.push(match point {
                Ok(p) => json!({ "tick": t.tick, "label": menu.want, "click_point": p }),
                Err(why) => json!({ "tick": t.tick, "label": menu.want, "refused": why }),
            });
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
        "screens": screens,
        "card_scans": scans,
        "control_candidates": clicks,
        "frame_fingerprint": format!("{:016x}", fingerprint(frame.ro_cells())),
        "proposal_slots_pending": frame.rw_dirty_mask().count_ones(),
    }))
}

pub(crate) fn replay_text(registry: &MasterRegistry, text: &str) -> Result<Value, String> {
    let trace: Trace =
        serde_json::from_str(text).map_err(|e| format!("trace is not valid: {e}"))?;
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
        r.register(&[
            &REGISTRY,
            &maelstrom_core::frame_sensors::REGISTRY,
            &crate::observed_control::REGISTRY,
        ])
        .unwrap();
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
    }

    #[test]
    fn a_pinned_screen_is_recognized_again_and_a_different_one_is_novel() {
        let out = replay_text(&registry(), SNAG).unwrap();
        let screens = out["screens"].as_array().unwrap();
        // Tick 2 repeats tick 1's facts except flow, so it still matches the pinned screen.
        assert_eq!(screens[0]["screen"], "patrol");
        // The pause tick changes the hypervisor rows: below the threshold it is a novel screen.
        assert_eq!(screens[1]["tick"], 4);
        assert_eq!(screens[1]["novel"], true);
    }

    #[test]
    fn a_menu_resolves_only_on_a_tick_that_woke_the_vision_model() {
        let out = replay_text(&registry(), SNAG).unwrap();
        let clicks = out["control_candidates"].as_array().unwrap();
        assert_eq!(clicks.len(), 1);
        assert_eq!(clicks[0]["tick"], 1);
        assert_eq!(clicks[0]["click_point"], json!([200, 220]));
    }

    #[test]
    fn the_supervisor_commits_a_nominal_card_and_escalates_one_that_overran_its_window() {
        let out = replay_text(&registry(), SNAG).unwrap();
        let scans = out["card_scans"].as_array().unwrap();
        assert_eq!(scans.len(), 2);
        assert_eq!(scans[0]["committed"], true);
        assert_eq!(scans[0]["escalated"], false);
        // Tick 3 ran 9 s against a window the default supervisor bounds far lower.
        assert_eq!(scans[1]["escalated"], true);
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
