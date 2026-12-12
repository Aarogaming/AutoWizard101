//! `capture_clock`: a source clock since boot mapped onto a host clock since runner start.

use maelstrom_core::capture_clock::CaptureClock;

/// Host started 3_600_000 ms after boot; frames are captured every 16 ms and delivered after
/// a delay that is 8 ms at best and up to 40 ms.
const BOOT_TO_HOST: u64 = 3_600_000;

#[test]
fn source_stamps_land_on_the_host_clock_within_the_fastest_delivery() {
    let mut clock = CaptureClock::new();
    let delays = [25u64, 40, 8, 31, 12, 19, 37, 8, 22];
    let mut last = None;
    for (k, delay) in delays.iter().cycle().take(60).enumerate() {
        let captured_host = 1_000 + 16 * k as u64;
        let source = captured_host + BOOT_TO_HOST;
        let got = clock
            .observe(source, captured_host + delay)
            .expect("stamped");
        last = Some((got, captured_host, *delay));
    }
    let (got, truth, delay) = last.expect("ran");
    // Once a fast frame has been seen, the estimate is late by exactly the fastest delay (8 ms).
    assert_eq!(got.captured_host_ms, truth + 8);
    assert_eq!(got.delivery_ms, delay - 8);
}

#[test]
fn the_estimate_is_never_after_arrival_and_slow_frames_show_their_lag() {
    let mut clock = CaptureClock::new();
    clock.observe(BOOT_TO_HOST + 100, 108).expect("stamped");
    let slow = clock.observe(BOOT_TO_HOST + 116, 176).expect("stamped");
    assert_eq!(slow.captured_host_ms, 124, "116 + the 8 ms best delay");
    assert_eq!(slow.delivery_ms, 52);
    let first = CaptureClock::new()
        .observe(BOOT_TO_HOST + 500, 530)
        .expect("stamped");
    assert!(first.captured_host_ms <= 530);
}

#[test]
fn a_missing_source_stamp_is_unknown_not_the_arrival_time() {
    assert!(CaptureClock::new().observe(0, 1_234).is_none());
}

#[test]
fn a_source_clock_reset_discards_the_old_offset() {
    let mut clock = CaptureClock::new();
    for k in 0..20u64 {
        clock
            .observe(BOOT_TO_HOST + 16 * k, 10 + 16 * k)
            .expect("stamped");
    }
    // The capturer restarts with a new epoch: source time goes backwards.
    let after = clock.observe(500, 400 + 20 * 16).expect("stamped");
    assert_eq!(after.delivery_ms, 0, "fresh window, not the stale offset");
    assert_eq!(after.captured_host_ms, 400 + 20 * 16);
    // A forward jump far beyond any delivery delay also resets.
    let mut clock = CaptureClock::new();
    clock.observe(10_000, 100).expect("stamped");
    let jumped = clock.observe(10_016, 100 + 16 + 5_000).expect("stamped");
    assert_eq!(jumped.delivery_ms, 0);
}
