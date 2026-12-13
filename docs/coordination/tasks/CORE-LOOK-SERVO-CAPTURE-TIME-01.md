# CORE-LOOK-SERVO-CAPTURE-TIME-01 — the host stamps readings at capture and steers the camera with the look servo

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Proposed for Codex by Claude, 2026-12-11, at the owner's request ("hand the look servo swap to codex too"); unclaimed until coordinator acknowledgment |
| Owner | Codex (`deck_pipe_server.rs` is under `MC-OBSERVED-RESUME-01`) |
| Mode | Offline, mock actuator; the servo's latency must be measured in Calibrate before live use |
| Depends on | the commit adding `maelstrom_core::{look_servo, capture_clock}` |

Background and comparison: [GEMINI-RESPONSIVENESS-REVIEW-20261211](../results/GEMINI-RESPONSIVENESS-REVIEW-20261211.md).

## 1. Capture time on one clock (found while checking Gemini's "stamp at birth" idea)

`WgcFrame::frame_timestamp_ms` is DWM `SystemRelativeTime` (ms since boot). The host's
monotonic clock (`runner_main.rs:918`) counts from runner start. Today:

- `deck_pipe_server.rs` ~5832 publishes `captured_ms = frame.frame_timestamp_ms` when present,
  else `now_ms`: two clocks in one field. The data service's watermarks
  (`data_service.rs` ~977/1184/1203: "not newer than", "lags target watermark") then compare
  unrelated numbers; after one boot-clock publish, host-clock observations read as hours old.
  Found by reading the code; no live incident is recorded.
- The tick path (`evaluate_tick(..., now_ms)` then `step_skeleton(readings, now_ms)`, ~12885)
  stamps readings and skeleton observations with the tick time, so a late frame looks fresh.

Change: keep one `CaptureClock` per capturer on the host; on each grabbed frame call
`frame.host_capture(&mut clock, host_now_ms)` and use `captured_host_ms` as the reading's
`captured_ms` and as the skeleton `Observation.timestamp_ns`. `None` (no DWM stamp) means
unknown capture time: keep today's sequence fallback but mark it, never mix clocks. Reset the
clock when the capturer or target changes.

## 2. Look servo in `steer-relative-look` (~6595)

Replace `leaf_executor::steering_error_to_relative_look_dx` with
`leaf_executor::servo_relative_look_dx`:

- one `LookServo` per tracked target on the host (yaw; a second for pitch when pitch steering
  lands), reset on takeover, hard stop, lease loss, target switch or goal clear;
- `captured_at_ms` = the aimed frame's `captured_host_ms` from part 1 (the servo is only as
  good as this stamp);
- `target_rate_rad_s` from the tracker (`target_tracker` velocity converted to bearing rate),
  0 when unknown;
- on a refused `actuate-relative-look`, call `servo.cancel_last()`;
- `actuation_latency_ms` from a Calibrate measurement (send a look, time until the frame
  shows it), stored with the workspace's look calibration; the 30 ms default is a placeholder.

The plain conversion stays for one-shot looks (`TurnCamera` trials), which are not a closed loop.

## Acceptance

- Mock frames with a boot-clock stamp and a host clock from runner start: published
  `captured_ms` and skeleton timestamps are on the host clock; no observation is rejected as
  stale for clock reasons; a frame without a stamp is marked unknown.
- `steer-relative-look` with a mock plant that delays moves: no overshoot past the
  `look_servo_tests` bounds; refused dispatch leaves no phantom move; reset on takeover.
- No live input. Full gate before handing back.
