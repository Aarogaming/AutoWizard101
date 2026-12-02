//! `PROP-STEER-01` paired-trace evidence: the filtered heading controller ([`FilteredPursuit`])
//! against committed pure pursuit, on recorded Wizard101 Bastion steering segments.
//!
//! Two layers, kept separate on purpose:
//! 1. **Recorded decisions.** At each segment's recorded decision pose, every controller must
//!    choose the same turn key the recorded run pressed (positive angle error = left = `A`).
//! 2. **Measured-physics simulation.** Forward speed, yaw rate and pose cadence are derived
//!    from the same recordings, not assumed. Each controller then drives three routes through a
//!    deterministic simulator with pose latency and heading jitter. This is a model of the
//!    avatar, not a live qualification: the paired live comparison is still pending.
//!
//! Run with `--nocapture` to see the comparison table.

use maelstrom_core::costmap::Vec2D;
use maelstrom_core::steering::{
    FilteredPid, FilteredPursuit, KinematicProfile, Pose2D, PurePursuitController, SteeringCommand,
};
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/bastion-steering-segments.json");

fn wrap(angle: f64) -> f64 {
    let tau = 2.0 * std::f64::consts::PI;
    (angle + std::f64::consts::PI).rem_euclid(tau) - std::f64::consts::PI
}

struct Segment {
    name: String,
    start: Vec2D,
    goal: Vec2D,
    /// First turn key pressed: `A` (left) or `D` (right).
    first_turn: char,
    /// `(time_ms, x, y, heading_rad)`.
    samples: Vec<(f64, f64, f64, f64)>,
    /// Recorded decision: issue time (ms), heading error (rad) and cross-track (units).
    decision: (f64, f64, f64),
}

fn segments() -> Vec<Segment> {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("fixture parses");
    fixture["segments"]
        .as_array()
        .expect("segments")
        .iter()
        .map(|s| {
            let pair = |v: &Value| Vec2D::new(v[0].as_f64().unwrap(), v[1].as_f64().unwrap());
            let edges = s["edges"].as_array().expect("edges");
            let first_turn = edges
                .iter()
                .find(|e| matches!(e[0].as_str(), Some("A" | "D")) && e[1] == false)
                .and_then(|e| e[0].as_str())
                .and_then(|k| k.chars().next())
                .expect("a turn key");
            let d = &s["decision"];
            let decision = (
                d["issued_ms"].as_f64().unwrap(),
                d["heading_error_rad"].as_f64().unwrap(),
                d["cross_track"].as_f64().unwrap(),
            );
            Segment {
                name: format!(
                    "{}/{}",
                    s["run"].as_str().unwrap(),
                    s["segment"].as_str().unwrap()
                ),
                start: pair(&s["start"]),
                goal: pair(&s["goal"]),
                first_turn,
                decision,
                samples: s["samples"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| {
                        (
                            p[0].as_f64().unwrap(),
                            p[1].as_f64().unwrap(),
                            p[2].as_f64().unwrap(),
                            p[3].as_f64().unwrap(),
                        )
                    })
                    .collect(),
            }
        })
        .collect()
}

/// Forward speed (units/s), yaw rate (rad/s) and median pose interval (s) from the recordings.
fn measured_physics(segs: &[Segment]) -> (f64, f64, f64) {
    let (mut dist, mut move_t, mut yaw, mut yaw_t) = (0.0, 0.0, 0.0, 0.0);
    let mut intervals = Vec::new();
    for s in segs {
        for w in s.samples.windows(2) {
            let (t0, x0, y0, h0) = w[0];
            let (t1, x1, y1, h1) = w[1];
            let dt = (t1 - t0) / 1000.0;
            intervals.push(dt);
            let d = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
            let dh = wrap(h1 - h0).abs();
            if d > 0.01 {
                dist += d;
                move_t += dt;
            }
            if dh > 1e-4 {
                yaw += dh;
                yaw_t += dt;
            }
        }
    }
    intervals.sort_by(f64::total_cmp);
    (dist / move_t, yaw / yaw_t, intervals[intervals.len() / 2])
}

fn turn_key(cmd: &SteeringCommand) -> Option<char> {
    match (cmd.turn_left_pulse_ms > 0, cmd.turn_right_pulse_ms > 0) {
        (true, false) => Some('A'),
        (false, true) => Some('D'),
        _ => None,
    }
}

const LOOKAHEAD: f64 = 120.0;
/// Larger than one tick of travel (~34 units at the measured 552 u/s and 62 ms) so the
/// simulated avatar cannot step over the arrival circle between observations.
const ARRIVAL: f64 = 40.0;

fn baseline(turn_rate: f64) -> PurePursuitController {
    PurePursuitController::new(LOOKAHEAD, turn_rate, ARRIVAL).with_heading_tolerance(0.05)
}

fn filtered(turn_rate: f64) -> FilteredPursuit {
    FilteredPursuit::new(
        baseline(turn_rate),
        FilteredPid::new(1.0, 0.0, 0.08, 0.15, -1.0, 1.0),
        KinematicProfile::Holonomic,
        0.0,
    )
}

#[test]
fn recorded_decision_poses_choose_the_recorded_turn_key() {
    let segs = segments();
    assert_eq!(segs.len(), 4);
    let (_, yaw_rate, _) = measured_physics(&segs);
    let mut drift_driven = 0;
    for s in &segs {
        let (issued, recorded_error, recorded_cross_track) = s.decision;
        // Pose sample nearest the recorded decision time.
        let &(_, x, y, h) = s
            .samples
            .iter()
            .min_by(|a, b| (a.0 - issued).abs().total_cmp(&(b.0 - issued).abs()))
            .unwrap();
        let pose = Pose2D::new(x, y, h);
        let path = [s.start, s.goal];
        let base = baseline(3.0).compute_steering(&pose, &path);
        // Geometry agrees with the recorded host's heading error at the same pose. Two of the
        // four decisions were driven by cross-track drift (3.8 and 7.0 units); segment-projected
        // lookahead reproduces those too (vertex-only lookahead missed them before).
        assert!(
            (base.angle_error_rad - recorded_error).abs() < 0.02,
            "{}: alpha {:+.4} vs recorded {:+.4} (cross-track {:.1})",
            s.name,
            base.angle_error_rad,
            recorded_error,
            recorded_cross_track
        );
        if recorded_cross_track > 0.0 {
            drift_driven += 1;
        }
        let calibrated = baseline(yaw_rate).compute_steering(&pose, &path);
        let mut f = filtered(yaw_rate);
        let filt = f.step(&pose, &path, 0.062);
        for (label, cmd) in [
            ("baseline", &base),
            ("calibrated", &calibrated),
            ("filtered", &filt),
        ] {
            assert_eq!(
                turn_key(cmd),
                Some(s.first_turn),
                "{label} key on {}",
                s.name
            );
        }
    }
    assert_eq!(drift_driven, 2, "two drift-driven recorded decisions");
}

/// Tiny deterministic LCG so the jitter is identical on every run and platform.
struct Lcg(u64);
impl Lcg {
    fn unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct Run {
    arrived: bool,
    ticks: u32,
    max_cross_track: f64,
    mean_cross_track: f64,
    flips: u32,
    turn_ms: u64,
}

fn cross_track(p: Vec2D, path: &[Vec2D]) -> f64 {
    path.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len2 = dx * dx + dy * dy;
            let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
            ((p.x - a.x - t * dx).powi(2) + (p.y - a.y - t * dy).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Drives one controller along `path`. The controller sees the pose one tick late, with
/// uniform heading jitter of `+-jitter_rad` and position jitter of `+-1` unit. Each tick holds
/// forward and turn for `min(pulse, tick)` at the measured speed and yaw rate.
fn simulate(
    mut decide: impl FnMut(&Pose2D, &[Vec2D], f64) -> SteeringCommand,
    path: &[Vec2D],
    start_heading: f64,
    (speed, yaw_rate, tick_s): (f64, f64, f64),
    jitter_rad: f64,
    seed: u64,
) -> Run {
    let mut rng = Lcg(seed);
    let mut truth = Pose2D::new(path[0].x, path[0].y, start_heading);
    let mut seen = truth;
    let mut run = Run::default();
    let mut last_key = None;
    let mut sum_ct = 0.0;
    let tick_ms = tick_s * 1000.0;
    for tick in 0..2000 {
        let cmd = decide(&seen, path, tick_s);
        if cmd.is_arrived {
            run.arrived = true;
            run.ticks = tick;
            break;
        }
        if let Some(key) = turn_key(&cmd) {
            if last_key.is_some_and(|k| k != key) {
                run.flips += 1;
            }
            last_key = Some(key);
        }
        let fwd_s = (cmd.forward_pulse_ms as f64).min(tick_ms) / 1000.0;
        let left_s = (cmd.turn_left_pulse_ms as f64).min(tick_ms) / 1000.0;
        let right_s = (cmd.turn_right_pulse_ms as f64).min(tick_ms) / 1000.0;
        run.turn_ms += ((left_s + right_s) * 1000.0) as u64;
        // Observation from the previous tick (one-sample latency), then advance the truth.
        seen = Pose2D::new(
            truth.x + rng.unit(),
            truth.y + rng.unit(),
            wrap(truth.yaw_rad + rng.unit() * jitter_rad),
        );
        truth.yaw_rad = wrap(truth.yaw_rad + yaw_rate * (left_s - right_s));
        truth.x += speed * fwd_s * truth.yaw_rad.cos();
        truth.y += speed * fwd_s * truth.yaw_rad.sin();
        let ct = cross_track(Vec2D::new(truth.x, truth.y), path);
        run.max_cross_track = run.max_cross_track.max(ct);
        sum_ct += ct;
        run.ticks = tick + 1;
    }
    run.mean_cross_track = sum_ct / run.ticks.max(1) as f64;
    run
}

fn routes(segs: &[Segment]) -> Vec<(&'static str, Vec<Vec2D>, f64)> {
    let approach = &segs
        .iter()
        .find(|s| s.name.ends_with("steering-0"))
        .unwrap();
    let initial = approach.samples[0].3;
    // The measured Bastion corner: ~328-unit legs meeting at ~100 degrees
    // (.local/bastion-steering-measured.json: tangentDistance 327.8, cornerDegrees 100.0).
    let corner = 100f64.to_radians();
    let leg = 328.0;
    let l_route = vec![
        Vec2D::new(0.0, 0.0),
        Vec2D::new(leg, 0.0),
        Vec2D::new(
            leg + leg * (std::f64::consts::PI - corner).cos(),
            leg * (std::f64::consts::PI - corner).sin(),
        ),
    ];
    let s_route: Vec<Vec2D> = (0..=12)
        .map(|i| {
            let x = i as f64 * 60.0;
            Vec2D::new(x, 90.0 * (x / 720.0 * 2.0 * std::f64::consts::PI).sin())
        })
        .collect();
    vec![
        (
            "recorded approach",
            vec![approach.start, approach.goal],
            initial,
        ),
        ("measured 100deg corner", l_route, 0.0),
        ("S-curve", s_route, 0.0),
    ]
}

#[test]
fn filtered_controller_versus_pure_pursuit_under_measured_physics() {
    let segs = segments();
    let physics = measured_physics(&segs);
    let (speed, yaw_rate, tick_s) = physics;
    // The recordings, not the controller default, set the avatar model.
    assert!((400.0..700.0).contains(&speed), "speed {speed:.0}");
    assert!((1.0..2.5).contains(&yaw_rate), "yaw rate {yaw_rate:.2}");
    println!(
        "measured: speed {speed:.0} u/s, yaw rate {yaw_rate:.2} rad/s ({:.0} deg/s), pose interval {:.0} ms",
        yaw_rate.to_degrees(),
        tick_s * 1000.0
    );
    println!(
        "{:<24}{:<8}{:<12}{:>8}{:>8}{:>9}{:>7}{:>9}",
        "route", "jitter", "controller", "arrive", "ticks", "max xt", "flips", "turn ms"
    );

    let mut totals = [[0.0f64; 3]; 3]; // [controller][max_xt, flips, misses]
    for (name, path, heading) in routes(&segs) {
        for jitter_deg in [0.0, 3.0] {
            let jitter = f64::to_radians(jitter_deg);
            let mut f = filtered(yaw_rate);
            let results = [
                (
                    "pp default",
                    simulate(
                        |p, r, _| baseline(3.0).compute_steering(p, r),
                        &path,
                        heading,
                        physics,
                        jitter,
                        7,
                    ),
                ),
                (
                    "pp measured",
                    simulate(
                        |p, r, _| baseline(yaw_rate).compute_steering(p, r),
                        &path,
                        heading,
                        physics,
                        jitter,
                        7,
                    ),
                ),
                (
                    "filtered",
                    simulate(
                        |p, r, dt| f.step(p, r, dt),
                        &path,
                        heading,
                        physics,
                        jitter,
                        7,
                    ),
                ),
            ];
            for (i, (label, run)) in results.iter().enumerate() {
                println!(
                    "{:<24}{:<8}{:<12}{:>8}{:>8}{:>9.1}{:>7}{:>9}",
                    name,
                    format!("{jitter_deg}deg"),
                    label,
                    run.arrived,
                    run.ticks,
                    run.max_cross_track,
                    run.flips,
                    run.turn_ms
                );
                totals[i][0] += run.max_cross_track;
                totals[i][1] += run.flips as f64;
                totals[i][2] += if run.arrived { 0.0 } else { 1.0 };
            }
        }
    }
    println!(
        "totals [max xt sum, flips, misses]: default {:?}, measured {:?}, filtered {:?}",
        totals[0], totals[1], totals[2]
    );

    // Every controller reaches every destination in the model.
    for (i, t) in totals.iter().enumerate() {
        assert_eq!(t[2], 0.0, "controller {i} missed a destination");
    }
    // Filtering must not trade A/D chatter for tracking: fewer or equal flips than the
    // calibrated pure pursuit, with summed peak cross-track no more than 25% worse.
    assert!(
        totals[2][1] <= totals[1][1],
        "filtered flips {} > pure pursuit {}",
        totals[2][1],
        totals[1][1]
    );
    assert!(
        totals[2][0] <= totals[1][0] * 1.25,
        "filtered cross-track {:.1} vs {:.1}",
        totals[2][0],
        totals[1][0]
    );
}

#[test]
fn turn_radius_profile_caps_yaw_and_never_pivots_when_throttle_is_required() {
    let pose = Pose2D::new(0.0, 0.0, 0.0);
    let left_turn = [Vec2D::new(0.0, 0.0), Vec2D::new(30.0, 200.0)];
    let hard_turn = [Vec2D::new(0.0, 0.0), Vec2D::new(-50.0, 200.0)];
    let (speed, yaw_rate) = (552.0, 1.52);
    let mut capped = FilteredPursuit::new(
        baseline(yaw_rate),
        FilteredPid::new(1.0, 0.0, 0.0, 0.15, -1.0, 1.0),
        KinematicProfile::TurnRadius {
            min_turn_radius: 400.0,
            requires_forward_throttle: true,
        },
        speed,
    );
    let cmd = capped.step(&pose, &left_turn, 0.062);
    assert!(cmd.turn_left_pulse_ms > 0 && cmd.forward_pulse_ms > 0);
    // Implied radius v*T / (omega*t) stays at or above the configured minimum.
    let radius = speed * cmd.forward_pulse_ms as f64 / (yaw_rate * cmd.turn_left_pulse_ms as f64);
    assert!(radius >= 399.0, "implied radius {radius:.0}");
    // A large error that would pivot in place becomes a forward arc instead.
    capped.reset();
    let arc = capped.step(&pose, &hard_turn, 0.062);
    assert!(
        arc.forward_pulse_ms > 0,
        "throttle-required avatar must not pivot"
    );
    // A pivot-capable avatar keeps the controller's turn-in-place for the same error.
    let mut pivot = filtered(yaw_rate);
    let spin = pivot.step(&pose, &hard_turn, 0.062);
    assert_eq!(spin.forward_pulse_ms, 0);
    assert!(spin.turn_left_pulse_ms > 0);
}

#[test]
fn invalid_tick_and_arrival_fail_closed() {
    let path = [Vec2D::new(0.0, 0.0), Vec2D::new(0.0, 300.0)];
    let mut f = filtered(1.52);
    for dt in [0.0, -1.0, f64::NAN] {
        let cmd = f.step(&Pose2D::new(0.0, 0.0, 1.4), &path, dt);
        assert_eq!(
            cmd.turn_left_pulse_ms + cmd.turn_right_pulse_ms,
            0,
            "dt {dt}"
        );
    }
    let done = f.step(&Pose2D::new(0.0, 295.0, 1.57), &path, 0.062);
    assert!(done.is_arrived);
    assert_eq!(done.forward_pulse_ms, 0);
}
