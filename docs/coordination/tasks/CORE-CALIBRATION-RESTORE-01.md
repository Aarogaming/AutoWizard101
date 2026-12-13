# CORE-CALIBRATION-RESTORE-01 — the Calibrate tally survives a host restart

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Proposed for Codex by Claude, 2026-12-11; unclaimed until coordinator acknowledgment |
| Owner | Codex (`calibration_runner.rs` is under `CORE-CARD-TRIAL-REPLAY-A1`; `deck_pipe_server.rs` under `MC-OBSERVED-RESUME-01`) |
| Mode | Offline |
| Depends on | the commit adding `maelstrom_core::calibration_restore` |

## Problem

`LIVE_QUALIFICATION_RECORD.md` (2026-12-10, "Not yet"): the calibration tally and promotions
are not persisted across host restarts. `HostCalibrationLedger` keeps `tallies` and
`failure_streaks` in memory; every trial already appends a full `CardTrialReceipt` to
`<data_root>/calibration_trials.jsonl`, but nothing reads it back.

## Built (core, offline)

`maelstrom_core::calibration_restore::restore_from_receipts(&text) -> RestoredCalibration`:
latest state per binding key in file order (timestamps restart at zero each session, so they
cannot order receipts), `Play` receipts never raise a status, torn or foreign lines are
skipped and counted. `RestoredBinding::tally()` gives the `CalibrationTally` to seed.

## Change

1. `HostCalibrationLedger::restore(data_root)`: read `calibration_trials.jsonl` if present,
   seed `tallies[key] = b.tally()` and `failure_streaks[key] = b.failures_in_a_row`, and return
   the `RestoredCalibration` so the host can log `skipped_lines`.
2. Call it once where the host creates its ledger (`deck_pipe_server.rs`), before the first
   `run-card`. Append `autocalibrate::calibration_progress_markdown(data_root)` (already
   built; it reads the same receipts) to the SQCF record the host writes (`deck_pipe_server.rs` ~10428).
3. Add `build_id` (the pinned build) and a wall-clock `recorded_unix_ms` to `CardTrialReceipt`
   (`#[serde(default)]`). Restore should then start a binding over when the current pinned
   build differs from its latest receipt's: a streak measured on an old build says nothing
   about the new one. Until then, restore counts receipts from every build.

## Acceptance

- Two passes, restart (new host on the same data root), one pass: the third pass promotes and
  stages the patch exactly once.
- A torn final line does not block startup; it is reported.
- `Play` still reads the manifest, never the restored tally.
- Full gate before handing back.
