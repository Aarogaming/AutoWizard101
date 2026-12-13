//! `calibration_restore`: the Calibrate tally survives a host restart via its receipts.

use maelstrom_core::calibration_restore::restore_from_receipts;
use maelstrom_core::mimicry::BindingStatus;

/// One receipt line shaped like the host's `CardTrialReceipt` (extra fields included, since
/// restore must ignore them).
fn line(
    key: &str,
    mode: &str,
    passed: bool,
    passes: u32,
    fails: u32,
    status: &str,
    ts: u64,
) -> String {
    format!(
        r#"{{"trial_id":"t-{ts}","binding_key":"{key}","mode":"{mode}","passed":{passed},"cleanup_verified":true,"passes_in_a_row":{passes},"failures_in_a_row":{fails},"binding_status":"{status}","promoted_to_verified":false,"stalled":false,"stall_bundle_path":null,"promotion_patch_id":null,"grade_detail":"x","primary_metric":1.0,"timestamp_ms":{ts}}}"#
    )
}

#[test]
fn the_latest_receipt_per_binding_restores_its_streaks_and_status() {
    let text = [
        line("MoveForward", "Calibrate", true, 1, 0, "Provisional", 100),
        line("TurnCamera", "Calibrate", false, 0, 1, "Provisional", 110),
        line("MoveForward", "Calibrate", true, 2, 0, "Provisional", 120),
        line("TurnCamera", "Calibrate", false, 0, 2, "Provisional", 130),
    ]
    .join("\n");
    let r = restore_from_receipts(&text);
    let mv = &r.bindings["MoveForward"];
    assert_eq!(
        (mv.status, mv.passes_in_a_row, mv.receipts),
        (BindingStatus::Provisional, 2, 2)
    );
    // One more measured pass after the restart promotes, as it would have without one.
    let mut tally = mv.tally();
    assert_eq!(tally.record(true), BindingStatus::Verified);
    assert_eq!(r.bindings["TurnCamera"].failures_in_a_row, 2);
    assert_eq!(r.skipped_lines, 0);
}

#[test]
fn file_order_wins_over_timestamps_that_restart_at_zero() {
    // A second host session: monotonic timestamps start again near zero.
    let text = [
        line(
            "MoveForward",
            "Calibrate",
            true,
            2,
            0,
            "Provisional",
            90_000,
        ),
        line("MoveForward", "Calibrate", false, 0, 1, "Provisional", 50),
    ]
    .join("\n");
    let mv = &restore_from_receipts(&text).bindings["MoveForward"];
    assert_eq!((mv.passes_in_a_row, mv.failures_in_a_row), (0, 1));
}

#[test]
fn play_receipts_never_raise_a_status() {
    let text = [
        line("Jump", "Calibrate", true, 1, 0, "Candidate", 1),
        line("Jump", "Play", true, 2, 0, "Verified", 2),
    ]
    .join("\n");
    let j = &restore_from_receipts(&text).bindings["Jump"];
    assert_eq!(j.status, BindingStatus::Candidate);
    assert_eq!(j.passes_in_a_row, 2);
}

#[test]
fn torn_and_foreign_lines_are_skipped_and_counted() {
    let good = line("MoveForward", "Calibrate", true, 1, 0, "Provisional", 1);
    let torn = &good[..good.len() / 2];
    let text = format!("{good}\n\n{{\"note\":\"hand edit\"}}\n{torn}\n");
    let r = restore_from_receipts(&text);
    assert_eq!(r.skipped_lines, 2);
    assert_eq!(r.bindings["MoveForward"].passes_in_a_row, 1);
    assert!(restore_from_receipts("").bindings.is_empty());
}
