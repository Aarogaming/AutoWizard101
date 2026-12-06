//! PROP-TRACK-01 replay on the live recognizer's own output (real detections, not synthetic boxes).
//!
//! `tests/fixtures/dodge-recognizer-vs-truth.txt` pairs what the C# `DodgeSpecialist` reported
//! just before each action in two recorded Dodge runs (player and threat positions, plus its own
//! threat velocity estimate) with the game's state at the same physics tick. The Rust
//! `ByteTrackAssociator` is fed only the recognizer's threat positions, at the real, irregular
//! action cadence. Its velocity and one-action lead are then compared with the C# estimate and with
//! raw chasing, on the same truth samples.
//!
//! Measured 2026-12-02: threat recall 0.948, player error 6.6 px. Velocity error is 9.5 px/s for
//! the Rust tracker and 9.0 px/s for C#. One-action lead error is 8.8 px (Rust), 8.3 px (C#) and
//! 22.4 px (raw chasing). The two trackers are equally accurate; Rust adds track identity and
//! coasting through missed frames.
//!
//! Truth pairing: the player matches the audit row at the capture tick, mobs the following row
//! (a measured one-row offset; see the fixture header). This measures the recognize-then-track
//! chain on recorded frames offline. It is not a live qualification, and both runs come from
//! one policy version.

use maelstrom_reflex::onnx_detector::UiDetectionBox;
use maelstrom_reflex::target_tracker::{ByteTrackAssociator, ByteTrackConfig, TrackedTarget};

const FIXTURE: &str = include_str!("fixtures/dodge-recognizer-vs-truth.txt");
/// Pixels per normalized unit on both axes (frame height), so tracker distances stay isotropic.
const SCALE: f64 = 720.0;
/// Approximate on-screen mob sprite extent in pixels.
const MOB_PX: f64 = 50.0;
/// A recognizer threat or a track "covers" a truth mob within this many pixels.
const MATCH_PX: f64 = 30.0;
/// Actions further apart than this start a fresh tracker (a pause, not a tracking gap).
const MAX_GAP_S: f64 = 1.0;

#[derive(Clone, Copy)]
struct Threat {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    known: bool,
}

#[derive(Clone, Copy)]
struct Truth {
    id: u32,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
}

struct Obs {
    t_s: f64,
    player_truth: (f64, f64),
    player_rec: Option<(f64, f64)>,
    threats: Vec<Threat>,
    truth: Vec<Truth>,
}

fn parse() -> Vec<(String, Vec<Obs>)> {
    let mut runs: Vec<(String, Vec<Obs>)> = Vec::new();
    for line in FIXTURE.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let n = |i: usize| -> f64 { f[i].parse().expect("fixture number") };
        match f.first().copied() {
            Some("S") => runs.push((f[1].to_owned(), Vec::new())),
            Some("A") => {
                let rec = if f[4] == "nan" {
                    None
                } else {
                    Some((n(4), n(5)))
                };
                runs.last_mut().expect("S before A").1.push(Obs {
                    t_s: n(1) / 1000.0,
                    player_truth: (n(2), n(3)),
                    player_rec: rec,
                    threats: Vec::new(),
                    truth: Vec::new(),
                });
            }
            Some("R") => {
                let o = runs
                    .last_mut()
                    .and_then(|r| r.1.last_mut())
                    .expect("A before R");
                o.threats.push(Threat {
                    x: n(1),
                    y: n(2),
                    vx: n(3),
                    vy: n(4),
                    known: f[5] == "1",
                });
            }
            Some("T") => {
                let o = runs
                    .last_mut()
                    .and_then(|r| r.1.last_mut())
                    .expect("A before T");
                o.truth.push(Truth {
                    id: n(1) as u32,
                    x: n(2),
                    y: n(3),
                    vx: n(4),
                    vy: n(5),
                });
            }
            _ => {}
        }
    }
    assert_eq!(runs.len(), 2, "fixture holds two recorded runs");
    runs
}

fn on_screen(t: &Truth) -> bool {
    (-40.0..=520.0).contains(&t.x) && (-40.0..=760.0).contains(&t.y)
}

fn dist(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    (ax - bx).hypot(ay - by)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn nearest_track(tracks: &[TrackedTarget], t: &Truth) -> Option<TrackedTarget> {
    tracks
        .iter()
        .map(|k| (dist(k.x * SCALE, k.y * SCALE, t.x, t.y), *k))
        .filter(|(d, _)| *d <= MATCH_PX)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, k)| k)
}

fn nearest_threat(threats: &[Threat], t: &Truth) -> Option<Threat> {
    threats
        .iter()
        .map(|r| (dist(r.x, r.y, t.x, t.y), *r))
        .filter(|(d, _)| *d <= MATCH_PX)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, r)| r)
}

#[test]
fn rust_tracker_versus_csharp_estimate_on_real_recognizer_output() {
    let (mut visible, mut detected) = (0usize, 0usize);
    let mut player_err = Vec::new();
    let (mut v_rust, mut v_cs) = (Vec::new(), Vec::new());
    let (mut lead_rust, mut lead_cs, mut lead_raw) = (Vec::new(), Vec::new(), Vec::new());
    for (run, obs) in parse() {
        let mut tracker = ByteTrackAssociator::new(ByteTrackConfig::default());
        let mut prev_t: Option<f64> = None;
        for (k, o) in obs.iter().enumerate() {
            let dt = prev_t.map(|p| o.t_s - p).unwrap_or(0.0);
            if prev_t.is_none() || !(0.0..=MAX_GAP_S).contains(&dt) {
                tracker.clear();
            }
            prev_t = Some(o.t_s);
            let dets: Vec<UiDetectionBox> = o
                .threats
                .iter()
                .map(|r| UiDetectionBox {
                    class_id: 0,
                    cx: (r.x / SCALE) as f32,
                    cy: (r.y / SCALE) as f32,
                    width: (MOB_PX / SCALE) as f32,
                    height: (MOB_PX / SCALE) as f32,
                    confidence: 0.9,
                })
                .collect();
            let _ = tracker.update(&dets, if dt > 0.0 { dt } else { 0.125 });
            let tracks: Vec<TrackedTarget> = tracker
                .confirmed_or_coasting_targets()
                .into_iter()
                .filter(|t| t.hits >= 3)
                .collect();
            if let Some((rx, ry)) = o.player_rec {
                player_err.push(dist(rx, ry, o.player_truth.0, o.player_truth.1));
            }
            let next = obs
                .get(k + 1)
                .filter(|n| (0.0..=MAX_GAP_S).contains(&(n.t_s - o.t_s)));
            for t in o.truth.iter().filter(|t| on_screen(t)) {
                visible += 1;
                let Some(r) = nearest_threat(&o.threats, t) else {
                    continue;
                };
                detected += 1;
                // Velocity: only samples where both estimators have one, scored on the same truth.
                if let (true, Some(track)) = (r.known, nearest_track(&tracks, t)) {
                    v_cs.push(dist(r.vx, r.vy, t.vx, t.vy));
                    v_rust.push(dist(track.vx * SCALE, track.vy * SCALE, t.vx, t.vy));
                    // One-action lead: where the same truth mob is at the next observation.
                    if let Some(n) = next {
                        if let Some(tn) = n.truth.iter().find(|x| x.id == t.id) {
                            let h = n.t_s - o.t_s;
                            let (lx, ly) = track.lead_position(h);
                            lead_rust.push(dist(lx * SCALE, ly * SCALE, tn.x, tn.y));
                            lead_cs.push(dist(r.x + r.vx * h, r.y + r.vy * h, tn.x, tn.y));
                            lead_raw.push(dist(r.x, r.y, tn.x, tn.y));
                        }
                    }
                }
            }
        }
        println!("run {run}: {} observations", obs.len());
    }
    let recall = detected as f64 / visible as f64;
    let (vr, vc) = (median(v_rust.clone()), median(v_cs.clone()));
    let (lr, lc, lw) = (
        median(lead_rust.clone()),
        median(lead_cs.clone()),
        median(lead_raw.clone()),
    );
    println!(
        "recognizer: player median error {:.1} px over {}; threat recall {recall:.3} ({detected}/{visible} on-screen truth mobs within {MATCH_PX} px)",
        median(player_err.clone()),
        player_err.len()
    );
    println!(
        "velocity median error over {} paired samples: Rust tracker {vr:.1} px/s vs C# recognizer {vc:.1} px/s",
        v_rust.len()
    );
    println!(
        "one-action lead median error over {} samples: Rust {lr:.1} px, C# {lc:.1} px, raw {lw:.1} px",
        lead_rust.len()
    );
    // Thresholds from the measured run (recall 0.948, player 6.6 px, velocity 9.5 vs 9.0 px/s,
    // lead 8.8 vs 8.3 vs 22.4 px) with margin, so regressions fail without flaking.
    assert!(
        v_rust.len() > 1500 && lead_rust.len() > 1500,
        "enough paired real samples"
    );
    assert!(recall > 0.9, "recognizer threat recall {recall:.3}");
    assert!(median(player_err) < 10.0, "recognizer player error");
    assert!(
        vr < 15.0 && vr <= vc * 1.25 + 2.0,
        "Rust velocity {vr:.1} vs C# {vc:.1}"
    );
    assert!(
        lr < lw * 0.6,
        "Rust lead {lr:.1} must clearly beat raw {lw:.1}"
    );
    assert!(lr <= lc * 1.25 + 2.0, "Rust lead {lr:.1} vs C# {lc:.1}");
}
