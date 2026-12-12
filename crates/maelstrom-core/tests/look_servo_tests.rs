//! `look_servo` against a simulated camera with capture and actuation latency.
//!
//! The plant: a move sent at `t` turns the camera at `t + ACT_MS`; a frame captured at `c`
//! shows every move sent at or before `c - ACT_MS`; the controller receives that frame at
//! `c + CAP_MS`. Ticks every 16 ms (60 Hz). Angles in degrees, left positive.

use maelstrom_core::look_servo::{AimSample, LookServo, LookServoConfig};

const TICK_MS: u64 = 16;
const ACT_MS: u64 = 30;
const CAP_MS: u64 = 33;
const COUNTS_PER_DEG: f64 = 6.5;
const MAX_STEP: i32 = 120;

/// Runs `ticks` ticks. `bearing(t_ms)` is the target's world bearing; `decide` turns the latest
/// sample into counts. Returns the camera angle per tick and the bearing per tick.
fn simulate(
    ticks: u64,
    bearing: impl Fn(u64) -> f64,
    mut decide: impl FnMut(u64, Option<AimSample>) -> i32,
) -> (Vec<f64>, Vec<f64>) {
    let mut sent: Vec<(u64, f64)> = Vec::new();
    let camera_at = |sent: &Vec<(u64, f64)>, t: u64| -> f64 {
        sent.iter()
            .filter(|(s, _)| s + ACT_MS <= t)
            .map(|(_, d)| d)
            .sum()
    };
    let (mut cams, mut bears) = (Vec::new(), Vec::new());
    for k in 1..=ticks {
        let now = k * TICK_MS;
        // Latest frame captured on a tick boundary at least CAP_MS ago.
        let sample = now.checked_sub(CAP_MS).map(|c| {
            let c = c / TICK_MS * TICK_MS;
            let rate = (bearing(c + 1) - bearing(c)) * 1_000.0;
            AimSample {
                captured_at_ms: c,
                error_deg: bearing(c) - camera_at(&sent, c),
                target_rate_deg_s: rate,
            }
        });
        let counts = decide(now, sample);
        sent.push((now, -f64::from(counts) / COUNTS_PER_DEG));
        cams.push(camera_at(&sent, now));
        bears.push(bearing(now));
    }
    (cams, bears)
}

/// The existing conversion: the whole measured error as one clamped move per tick.
fn naive(sample: Option<AimSample>) -> i32 {
    sample.map_or(0, |s| {
        let raw = (-s.error_deg * COUNTS_PER_DEG).round();
        raw.clamp(-f64::from(MAX_STEP), f64::from(MAX_STEP)) as i32
    })
}

fn servo() -> LookServo {
    LookServo::new(LookServoConfig {
        actuation_latency_ms: ACT_MS as f64,
        ..LookServoConfig::default()
    })
    .expect("valid config")
}

#[test]
fn a_step_to_a_still_target_settles_without_the_naive_overshoot() {
    let target = |_t: u64| 30.0;
    let (naive_cam, _) = simulate(120, target, |_, s| naive(s));
    let mut sv = servo();
    let (servo_cam, _) = simulate(120, target, |now, s| {
        sv.step(now, s.as_ref(), COUNTS_PER_DEG, MAX_STEP)
            .expect("valid")
            .counts
    });
    let peak = |cam: &[f64]| cam.iter().copied().fold(f64::MIN, f64::max);
    // The naive loop re-corrects for moves it already sent: it overshoots a lot.
    assert!(peak(&naive_cam) > 45.0, "naive peak {}", peak(&naive_cam));
    // The servo overshoots by at most a degree and is on target within about one second.
    assert!(peak(&servo_cam) < 31.0, "servo peak {}", peak(&servo_cam));
    let settled = servo_cam[60..].iter().all(|a| (a - 30.0).abs() < 0.5);
    assert!(settled, "servo after 1 s: {:?}", &servo_cam[60..64]);
}

#[test]
fn lead_tracks_a_moving_target_closer_than_without_it() {
    let moving = |t: u64| 10.0 + 20.0 * t as f64 / 1_000.0;
    let tracking_error = |use_rate: bool| {
        let mut sv = servo();
        let (cam, bear) = simulate(180, moving, |now, s| {
            let s = s.map(|mut s| {
                if !use_rate {
                    s.target_rate_deg_s = 0.0;
                }
                s
            });
            sv.step(now, s.as_ref(), COUNTS_PER_DEG, MAX_STEP)
                .expect("valid")
                .counts
        });
        // Mean absolute error over the last second, once the transient has passed.
        cam[120..]
            .iter()
            .zip(&bear[120..])
            .map(|(c, b)| (b - c).abs())
            .sum::<f64>()
            / 60.0
    };
    let with_lead = tracking_error(true);
    let without = tracking_error(false);
    assert!(with_lead < 1.0, "with lead {with_lead}");
    assert!(with_lead < without / 2.0, "{with_lead} vs {without}");
}

#[test]
fn a_lost_target_decays_the_look_to_a_stop_instead_of_spinning() {
    let mut sv = servo();
    let sample = |c: u64| AimSample {
        captured_at_ms: c,
        error_deg: 90.0,
        target_rate_deg_s: 0.0,
    };
    for k in 1..=10u64 {
        sv.step(
            k * TICK_MS,
            Some(&sample(k * TICK_MS - 16)),
            COUNTS_PER_DEG,
            MAX_STEP,
        )
        .expect("valid");
    }
    assert!(sv.rate_deg_s() > 50.0, "turning toward the target");
    let mut moved_after = 0i64;
    for k in 11..=80u64 {
        let step = sv
            .step(k * TICK_MS, None, COUNTS_PER_DEG, MAX_STEP)
            .expect("valid");
        assert!(step.predicted_error_deg.is_none());
        if k > 60 {
            moved_after += i64::from(step.counts.abs());
        }
    }
    assert_eq!(sv.rate_deg_s(), 0.0);
    assert_eq!(
        moved_after, 0,
        "still moving a second after losing the target"
    );
}

#[test]
fn a_stale_sample_counts_as_no_sample() {
    let mut sv = servo();
    let old = AimSample {
        captured_at_ms: 0,
        error_deg: 45.0,
        target_rate_deg_s: 0.0,
    };
    let step = sv
        .step(5_000, Some(&old), COUNTS_PER_DEG, MAX_STEP)
        .expect("valid");
    assert_eq!(step.counts, 0);
    assert!(step.predicted_error_deg.is_none());
}

#[test]
fn a_slow_target_is_followed_through_the_sub_count_carry() {
    // 0.5 deg/s is 0.05 counts per tick: rounding alone would move in one-count bursts; with
    // the carry the camera stays within 0.3 degrees of the target.
    let slow = |t: u64| 0.5 * t as f64 / 1_000.0;
    let mut sv = servo();
    let (cam, bear) = simulate(240, slow, |now, s| {
        sv.step(now, s.as_ref(), COUNTS_PER_DEG, MAX_STEP)
            .expect("valid")
            .counts
    });
    assert!(cam[239] > 1.5, "camera followed: {}", cam[239]);
    assert!(
        (bear[239] - cam[239]).abs() < 0.3,
        "{} vs {}",
        bear[239],
        cam[239]
    );
}

#[test]
fn a_refused_dispatch_is_forgotten() {
    let mut sv = servo();
    let s = AimSample {
        captured_at_ms: 0,
        error_deg: 20.0,
        target_rate_deg_s: 0.0,
    };
    let first = sv
        .step(16, Some(&s), COUNTS_PER_DEG, MAX_STEP)
        .expect("valid");
    assert!(first.counts < 0);
    sv.cancel_last();
    assert_eq!(sv.rate_deg_s(), 0.0);
    // The refused move is not subtracted: the next tick still sees the whole error.
    let second = sv
        .step(32, Some(&s), COUNTS_PER_DEG, MAX_STEP)
        .expect("valid");
    assert_eq!(second.predicted_error_deg, Some(20.0));
}

#[test]
fn invalid_tuning_and_calibration_are_refused() {
    assert!(LookServo::new(LookServoConfig {
        omega: 0.0,
        ..LookServoConfig::default()
    })
    .is_err());
    assert!(LookServo::new(LookServoConfig {
        actuation_latency_ms: f64::NAN,
        ..LookServoConfig::default()
    })
    .is_err());
    let mut sv = servo();
    assert!(sv.step(16, None, 0.0, MAX_STEP).is_err());
    assert!(sv.step(16, None, COUNTS_PER_DEG, 0).is_err());
    let nan = AimSample {
        captured_at_ms: 0,
        error_deg: f64::NAN,
        target_rate_deg_s: 0.0,
    };
    assert_eq!(
        sv.step(32, Some(&nan), COUNTS_PER_DEG, MAX_STEP)
            .expect("valid")
            .counts,
        0
    );
}
