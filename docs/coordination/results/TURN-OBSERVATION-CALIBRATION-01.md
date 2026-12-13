# Turn observation calibration

Run `cargo run -p maelstrom-fallback --bin maelstrom-turn-calibration -- <encounter-directory>`
on a finalized paired recording. The generic pass accepts separate timestamped observation
windows and measures decision-screen coverage, available decision context and
within-window cadence. The Wizard101 adapter reads the existing tree stream.
Successive visible hands may belong to the same round. Candidate metadata
stays unqualified. Each source trace and the encounter receipt have a digest.

## Twoface mentorship baseline

The report at `.local/twoface-mentor-20261126-210633/session/turn-calibration.json`
contains 623 samples in 11 windows. In 177 hand-visible samples, zero had
qualified round, card-option or actor data. The median within-window interval
was 998.6 ms and the maximum was 5,015.0 ms. A visual contact sheet covering
04:00–06:00 shows both planning hands and animations, including a card raised
on hover. The ending frames separately show rewards and the return. Video
integrity failed (38,513 encoded versus 34,304 submitted frames). Preserve the
video for scene review and the backend clock for cadence. Frame-exact reaction
latency and per-round outcome labels remain unknown.

## Repository audit and integration

- The native Review card and `build_combat_replay.py` already join qualified
  paired recordings. Preserve their video integrity check. This pass reuses
  the replay tool's digest and JSON readers and can audit backend coverage
  independently when exact video alignment fails.
- The Rust core round resolver models direct and scheduled effects. The W101
  turn evaluator and coach already rank bound choices and withhold ambiguous
  suggestions. Three resolver, 34 evaluator and four coach tests passed.
  These tests use existing fixtures. This encounter supplies no qualified
  coach snapshot for comparing proposals with the player's choices.
- Recent experience episode scoring (`61d9b1da`) accepts timed actions and a
  terminal receipt. A human-played victory belongs to mentorship evidence;
  passing it in as an automated farm success would corrupt the baseline.
- Operation trace IDs (`6ebe20e8`) can correlate future card operations.
  Existing window-local observation timestamps remain the measurement clock.
  The world-registry reader (`2b506a18`) supplies arrival candidates for
  navigation, independently of combat result recognition.

The next capture should retain matched source-frame IDs at planning entry,
hover, selection and return to the arena, plus an independently identified
wizard and target. Compare each accepted round, card and target against those
labels on a held-out fight before changing decision weights or click timing.
