//! Human pace: how long a real player holds keys, how long they pause between presses and how
//! fast they move the mouse, measured from a recorded demonstration.
//!
//! Why: Maelstrom is a human-machine interface. Its inputs should look and time like a
//! person's, not millisecond bursts. The owner (2026-12-08): "humans usually react in seconds,
//! not ms". The owner's 2026-12-04 Minecraft demonstration (`inputs.jsonl` from the teach
//! recorder: foreground W/Space key edges plus raw relative mouse counts) is the source, so the
//! numbers are the owner's own, not invented defaults.
//!
//! Input format, one JSON object per line: `{"kind":"key","key":"W","down":true,"t_ms":..}` or
//! `{"kind":"mouse","dx":-1,"dy":0,"t_ms":..}`. Other lines are ignored.
//!
//! Fails closed: a demonstration with fewer than [`MIN_SAMPLES`] holds of a key gives `None` for
//! that key, never a default. Callers then keep their conservative fallback and say so.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.learn.human-pace",
        inputs: &["demonstration-inputs-jsonl"],
        outputs: &["human-pace"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Fewest samples behind any reported statistic.
pub const MIN_SAMPLES: usize = 5;
/// Mouse events closer than this belong to one look gesture. Raw input arrives every ~1-16 ms
/// while the hand moves; 150 ms of silence is a pause between gestures.
const GESTURE_GAP_MS: u64 = 150;

/// 25th, 50th and 75th percentiles of one quantity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quartiles {
    pub p25: f64,
    pub p50: f64,
    pub p75: f64,
    pub samples: usize,
}

/// A demonstration's pace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct HumanPace {
    /// Per key: how long it was held, in ms.
    pub hold_ms: BTreeMap<String, Quartiles>,
    /// Gap between releasing any key and the next press, in ms.
    pub gap_between_presses_ms: Option<Quartiles>,
    /// Length of one continuous mouse gesture, in ms.
    pub look_gesture_ms: Option<Quartiles>,
    /// Horizontal mouse travel per gesture, in raw device counts (absolute).
    pub look_gesture_counts: Option<Quartiles>,
    /// Pause between look gestures, in ms.
    pub look_pause_ms: Option<Quartiles>,
}

fn quartiles(mut v: Vec<f64>) -> Option<Quartiles> {
    if v.len() < MIN_SAMPLES {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    Some(Quartiles {
        p25: at(0.25),
        p50: at(0.5),
        p75: at(0.75),
        samples: v.len(),
    })
}

/// Measures the pace of a demonstration's input log.
pub fn human_pace_from_jsonl(text: &str) -> HumanPace {
    let mut down_at: BTreeMap<String, u64> = BTreeMap::new();
    let mut holds: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut gaps = Vec::new();
    let mut last_release: Option<u64> = None;
    let (mut g_len, mut g_counts, mut g_pause) = (Vec::new(), Vec::new(), Vec::new());
    // Current gesture: (start, last event, |dx| sum).
    let mut gesture: Option<(u64, u64, f64)> = None;
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(t) = v["t_ms"].as_u64() else {
            continue;
        };
        match v["kind"].as_str() {
            Some("key") => {
                let (Some(key), Some(down)) = (v["key"].as_str(), v["down"].as_bool()) else {
                    continue;
                };
                if down {
                    // Auto-repeat sends repeated downs; only the first edge starts a hold.
                    if !down_at.contains_key(key) {
                        if let Some(r) = last_release.take() {
                            gaps.push(t.saturating_sub(r) as f64);
                        }
                        down_at.insert(key.to_string(), t);
                    }
                } else if let Some(d) = down_at.remove(key) {
                    holds
                        .entry(key.to_string())
                        .or_default()
                        .push(t.saturating_sub(d) as f64);
                    last_release = Some(t);
                }
            }
            Some("mouse") => {
                let dx = v["dx"].as_f64().unwrap_or(0.0).abs();
                gesture = Some(match gesture {
                    Some((s, last, c)) if t.saturating_sub(last) <= GESTURE_GAP_MS => {
                        (s, t, c + dx)
                    }
                    Some((s, last, c)) => {
                        g_len.push(last.saturating_sub(s) as f64);
                        g_counts.push(c);
                        g_pause.push(t.saturating_sub(last) as f64);
                        (t, t, dx)
                    }
                    None => (t, t, dx),
                });
            }
            _ => {}
        }
    }
    if let Some((s, last, c)) = gesture {
        g_len.push(last.saturating_sub(s) as f64);
        g_counts.push(c);
    }
    HumanPace {
        hold_ms: holds
            .into_iter()
            .filter_map(|(k, v)| quartiles(v).map(|q| (k, q)))
            .collect(),
        gap_between_presses_ms: quartiles(gaps),
        look_gesture_ms: quartiles(g_len),
        look_gesture_counts: quartiles(g_counts),
        look_pause_ms: quartiles(g_pause),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: &str, down: bool, t: u64) -> String {
        format!(r#"{{"kind":"key","key":"{k}","down":{down},"t_ms":{t}}}"#)
    }

    #[test]
    fn holds_gaps_and_gestures_are_measured() {
        let mut lines = Vec::new();
        // Six W holds of 400..900 ms with 1 s gaps (five gaps); a repeated down mid-hold is ignored.
        let mut t = 0;
        for i in 0..6u64 {
            lines.push(key("W", true, t));
            lines.push(key("W", true, t + 50));
            lines.push(key("W", false, t + 400 + i * 100));
            t += 400 + i * 100 + 1000;
        }
        // Six mouse gestures: 3 events 10 ms apart moving 5 counts each, 500 ms apart.
        let mut m = 100_000;
        for _ in 0..6 {
            for j in 0..3 {
                lines.push(format!(
                    r#"{{"kind":"mouse","dx":-5,"dy":0,"t_ms":{}}}"#,
                    m + j * 10
                ));
            }
            m += 520;
        }
        lines.push("not json".into());
        let p = human_pace_from_jsonl(&lines.join("\n"));
        let w = p.hold_ms["W"];
        assert_eq!((w.samples, w.p50), (6, 700.0));
        assert_eq!(p.gap_between_presses_ms.unwrap().p50, 1000.0);
        let g = p.look_gesture_ms.unwrap();
        assert_eq!((g.samples, g.p50), (6, 20.0));
        assert_eq!(p.look_gesture_counts.unwrap().p50, 15.0);
        assert_eq!(p.look_pause_ms.unwrap().p50, 500.0);
    }

    #[test]
    fn too_few_samples_report_nothing() {
        let text = [key("Space", true, 0), key("Space", false, 200)].join("\n");
        let p = human_pace_from_jsonl(&text);
        assert!(p.hold_ms.is_empty());
        assert!(p.gap_between_presses_ms.is_none());
        assert!(p.look_gesture_ms.is_none());
    }
}
