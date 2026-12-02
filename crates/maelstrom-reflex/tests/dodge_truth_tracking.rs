//! PROP-TRACK-01 replay on real game trajectories (not synthetic paths).
//!
//! `tests/fixtures/dodge-truth-trajectories.txt` holds the Dodge demo's own reported player and
//! mob state from two recorded evaluation runs (about 13 s each, 15 rows/s). Detections are made
//! from that truth with deterministic pixel noise, dropped frames and low-confidence "occluded"
//! frames, so these tests measure the tracker's association and lead prediction on real motion
//! and real crossings. They do not measure a detector: the boxes are synthetic.
//!
//! The thresholds below were set from the measured values printed by each test, with margin, so a
//! regression in association or the Kalman lead shows up as a failure.

use maelstrom_reflex::onnx_detector::UiDetectionBox;
use maelstrom_reflex::target_tracker::{
    evaluate_tracking_replay, ByteTrackAssociator, ByteTrackConfig, TrackingReplaySample,
};
use std::collections::HashMap;

const FIXTURE: &str = include_str!("fixtures/dodge-truth-trajectories.txt");
const VIEW_W: f64 = 480.0;
const VIEW_H: f64 = 720.0;
/// Approximate on-screen mob sprite extent in pixels (Dodge mob art is roughly 50 px across).
const MOB_PX: f64 = 50.0;
/// A track counts as "on" a truth mob when its centre is within this many pixels.
const MATCH_PX: f64 = 25.0;

#[derive(Clone, Copy)]
struct Mob {
    id: u32,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
}

struct Frame {
    dt_s: f64,
    player: (f64, f64),
    mobs: Vec<Mob>,
}

struct Segment {
    run: String,
    frames: Vec<Frame>,
}

fn parse() -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    for line in FIXTURE.lines() {
        let mut f = line.split_whitespace();
        let num =
            |s: Option<&str>| -> f64 { s.and_then(|v| v.parse().ok()).expect("fixture number") };
        match f.next() {
            Some("S") => segments.push(Segment {
                run: f.next().expect("run").to_owned(),
                frames: Vec::new(),
            }),
            Some("F") => {
                let seg = segments.last_mut().expect("S before F");
                let dt_s = num(f.next());
                let x = num(f.next());
                let y = num(f.next());
                seg.frames.push(Frame {
                    dt_s,
                    player: (x, y),
                    mobs: Vec::new(),
                });
            }
            Some("M") => {
                let frame = segments
                    .last_mut()
                    .and_then(|s| s.frames.last_mut())
                    .expect("F before M");
                let id = num(f.next()) as u32;
                let (x, y, vx, vy) = (num(f.next()), num(f.next()), num(f.next()), num(f.next()));
                frame.mobs.push(Mob { id, x, y, vx, vy });
            }
            _ => {}
        }
    }
    assert_eq!(segments.len(), 2, "fixture holds two recorded segments");
    segments
}

/// Deterministic per-sample hash in `[0, 1)` so every run perturbs the same detections the same way.
fn unit(seed: u64) -> f64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Turns one truth mob into a normalized detection: +-2 px jitter, 10% missed, 10% low-confidence.
fn detect(m: &Mob, frame: usize, salt: u64) -> Option<UiDetectionBox> {
    let s = (frame as u64) << 20 ^ (m.id as u64) << 4 ^ salt;
    let roll = unit(s);
    if roll < 0.10 {
        return None;
    }
    let confidence = if roll < 0.20 { 0.30 } else { 0.90 };
    let jx = (unit(s ^ 0xA1) - 0.5) * 4.0;
    let jy = (unit(s ^ 0xB2) - 0.5) * 4.0;
    Some(UiDetectionBox {
        class_id: 0,
        cx: ((m.x + jx) / VIEW_W) as f32,
        cy: ((m.y + jy) / VIEW_H) as f32,
        width: (MOB_PX / VIEW_W) as f32,
        height: (MOB_PX / VIEW_H) as f32,
        confidence,
    })
}

fn px_dist(track_xy: (f64, f64), m: &Mob) -> f64 {
    ((track_xy.0 * VIEW_W - m.x).powi(2) + (track_xy.1 * VIEW_H - m.y).powi(2)).sqrt()
}

#[test]
fn bytetrack_holds_mob_identity_through_real_dodge_crossings() {
    let mut total_assignments = 0usize;
    let mut total_switches = 0usize;
    let mut vel_errors: Vec<f64> = Vec::new();
    for seg in parse() {
        let mut tracker = ByteTrackAssociator::new(ByteTrackConfig::default());
        let mut last_track_for: HashMap<u32, u64> = HashMap::new();
        let mut switches = 0usize;
        let mut assignments = 0usize;
        for (k, frame) in seg.frames.iter().enumerate() {
            let dets: Vec<UiDetectionBox> = frame
                .mobs
                .iter()
                .filter_map(|m| detect(m, k, 0x7A11))
                .collect();
            let dt = if frame.dt_s > 0.0 {
                frame.dt_s
            } else {
                1.0 / 15.0
            };
            let _ = tracker.update(&dets, dt);
            let tracks = tracker.confirmed_or_coasting_targets();
            for m in &frame.mobs {
                let Some(best) = tracks
                    .iter()
                    .map(|t| (px_dist((t.x, t.y), m), t))
                    .filter(|(d, _)| *d <= MATCH_PX)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, t)| t)
                else {
                    continue;
                };
                assignments += 1;
                if let Some(prev) = last_track_for.insert(m.id, best.track_id) {
                    if prev != best.track_id {
                        switches += 1;
                    }
                }
                if best.hits >= 6 {
                    let evx = best.vx * VIEW_W - m.vx;
                    let evy = best.vy * VIEW_H - m.vy;
                    vel_errors.push((evx * evx + evy * evy).sqrt());
                }
            }
        }
        println!(
            "segment {}: {} assignments, {} identity switches",
            seg.run, assignments, switches
        );
        total_assignments += assignments;
        total_switches += switches;
    }
    vel_errors.sort_by(f64::total_cmp);
    let median_vel_err = vel_errors[vel_errors.len() / 2];
    let switch_rate = total_switches as f64 / total_assignments as f64;
    println!(
        "total {total_assignments} assignments, {total_switches} switches ({:.2}%), median velocity error {median_vel_err:.1} px/s over {} samples",
        switch_rate * 100.0,
        vel_errors.len()
    );
    assert!(total_assignments > 2000, "tracker must follow most mobs");
    assert!(switch_rate < 0.01, "identity switch rate {switch_rate:.4}");
    assert!(
        median_vel_err < 40.0,
        "median velocity error {median_vel_err:.1} px/s"
    );
}

/// Paired lead-error comparison for one single-target trajectory.
///
/// `evaluate_tracking_replay` scores a frame with no estimate as if it guessed the screen centre
/// (0.5, 0.5); on real mobs entering at a screen edge that placeholder dominates the RMSE and hides
/// the lead. Here only frames where both estimators have an estimate are scored, and the frames
/// where raw chasing had an estimate but the tracker had not yet confirmed are counted separately.
struct PairedLead {
    raw_sq: f64,
    kalman_sq: f64,
    paired: usize,
    tracker_warmup: usize,
}

fn paired_lead(samples: &[TrackingReplaySample]) -> PairedLead {
    let cfg = ByteTrackConfig::default();
    let mut tracker = ByteTrackAssociator::new(cfg);
    let mut raw: Option<(f64, f64)> = None;
    let mut out = PairedLead {
        raw_sq: 0.0,
        kalman_sq: 0.0,
        paired: 0,
        tracker_warmup: 0,
    };
    for s in samples {
        if let Some(d) = s
            .detections
            .iter()
            .find(|d| d.confidence >= cfg.high_conf_threshold)
        {
            raw = Some((d.cx as f64, d.cy as f64));
        }
        let _ = tracker.update(&s.detections, s.dt_s);
        let lead = tracker
            .primary_target(Some(0))
            .map(|t| t.lead_position(s.capture_to_input_latency_s));
        match (raw, lead) {
            (Some(r), Some(k)) => {
                let (tx, ty) = s.truth_at_actuation;
                out.raw_sq += ((r.0 - tx) * VIEW_W).powi(2) + ((r.1 - ty) * VIEW_H).powi(2);
                out.kalman_sq += ((k.0 - tx) * VIEW_W).powi(2) + ((k.1 - ty) * VIEW_H).powi(2);
                out.paired += 1;
            }
            (Some(_), None) => out.tracker_warmup += 1,
            _ => {}
        }
    }
    out
}

#[test]
fn kalman_lead_beats_raw_centroid_on_real_mob_paths() {
    // One single-target replay per truth mob seen for at least 20 rows. Actuation happens one
    // row (about 67 ms) after capture, so the truth to hit is the mob's next recorded position.
    let (mut raw_sq, mut kalman_sq, mut paired, mut warmup) = (0.0, 0.0, 0usize, 0usize);
    let (mut replays, mut kalman_wins) = (0usize, 0usize);
    let (mut eval_raw, mut eval_kalman) = (0.0, 0.0);
    for seg in parse() {
        let mut paths: HashMap<u32, Vec<(usize, Mob)>> = HashMap::new();
        for (k, frame) in seg.frames.iter().enumerate() {
            for m in &frame.mobs {
                paths.entry(m.id).or_default().push((k, *m));
            }
        }
        let mut ids: Vec<u32> = paths.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let path = &paths[&id];
            if path.len() < 20 {
                continue;
            }
            let samples: Vec<TrackingReplaySample> = path
                .windows(2)
                .filter(|w| w[1].0 == w[0].0 + 1)
                .map(|w| {
                    let (k, m) = w[0];
                    let next = w[1].1;
                    TrackingReplaySample {
                        dt_s: seg.frames[k].dt_s.max(1.0 / 15.0),
                        capture_to_input_latency_s: seg.frames[k + 1].dt_s,
                        truth_at_actuation: (next.x / VIEW_W, next.y / VIEW_H),
                        detections: detect(&m, k, 0x5EED).into_iter().collect(),
                    }
                })
                .collect();
            let p = paired_lead(&samples);
            let e = evaluate_tracking_replay(&samples, 0, ByteTrackConfig::default());
            eval_raw += e.raw_rmse * VIEW_H;
            eval_kalman += e.kalman_rmse * VIEW_H;
            if p.paired == 0 {
                continue;
            }
            replays += 1;
            if p.kalman_sq < p.raw_sq {
                kalman_wins += 1;
            }
            raw_sq += p.raw_sq;
            kalman_sq += p.kalman_sq;
            paired += p.paired;
            warmup += p.tracker_warmup;
        }
    }
    let raw_px = (raw_sq / paired as f64).sqrt();
    let kalman_px = (kalman_sq / paired as f64).sqrt();
    println!(
        "{replays} mob replays, {paired} paired frames: lead RMSE raw {raw_px:.1} px vs kalman {kalman_px:.1} px; kalman better on {kalman_wins}; tracker warm-up frames {warmup}"
    );
    println!(
        "evaluate_tracking_replay on the same replays (centre placeholder included): mean raw {:.1} px vs kalman {:.1} px",
        eval_raw / replays as f64,
        eval_kalman / replays as f64
    );
    assert!(replays >= 30, "enough real trajectories");
    assert!(
        kalman_px < raw_px * 0.35,
        "lead prediction must clearly beat raw chasing"
    );
    assert!(
        kalman_wins * 10 >= replays * 8,
        "kalman better on >= 80% of mobs"
    );
}

#[test]
fn kalman_lead_on_the_step_moving_player_is_reported_not_assumed() {
    // The recorded player moves in short discrete steps, a regime a constant-velocity filter is
    // not built for. Record the comparison and only require that the tracker does not do
    // materially worse than raw chasing.
    for seg in parse() {
        let samples: Vec<TrackingReplaySample> = seg
            .frames
            .windows(2)
            .enumerate()
            .map(|(k, w)| {
                let p = Mob {
                    id: 9_999,
                    x: w[0].player.0,
                    y: w[0].player.1,
                    vx: 0.0,
                    vy: 0.0,
                };
                TrackingReplaySample {
                    dt_s: w[0].dt_s.max(1.0 / 15.0),
                    capture_to_input_latency_s: w[1].dt_s,
                    truth_at_actuation: (w[1].player.0 / VIEW_W, w[1].player.1 / VIEW_H),
                    detections: detect(&p, k, 0x9A7E).into_iter().collect(),
                }
            })
            .collect();
        let p = paired_lead(&samples);
        let raw_px = (p.raw_sq / p.paired as f64).sqrt();
        let kalman_px = (p.kalman_sq / p.paired as f64).sqrt();
        println!(
            "player {}: {} paired frames, lead RMSE raw {raw_px:.1} px vs kalman {kalman_px:.1} px",
            seg.run, p.paired
        );
        assert!(p.paired > 150);
        assert!(
            kalman_px <= raw_px * 1.25 + 2.0,
            "tracker materially worse than raw on the player"
        );
    }
}
