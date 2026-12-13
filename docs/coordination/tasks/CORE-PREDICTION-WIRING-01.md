# CORE-PREDICTION-WIRING-01 — Calibrate trials and the deck host use the prediction ledger

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Proposed for Codex by Claude, 2026-12-11, at the owner's request ("wire the ledger into the Calibrate trial grading / wire it into the deck host next"); unclaimed until coordinator acknowledgment |
| Owner | Codex (both target files are under active Codex claims) |
| Mode | Offline, mock actuator only |
| Depends on | `015e60c4` (ledger), the commit that adds `expect_trial` / `grade_trial` / `tick` |

Read [the collaboration contract](../EXTERNAL_AGENT_GUIDE.md) and root AGENTS.md.

## Why this is a handoff

The owner asked Claude to wire `PROP-PREDICTION-LEDGER-01` into Calibrate grading and the deck
host. Both call sites sit in files Codex holds with uncommitted work:

- `crates/maelstrom-platform/src/deck_pipe_server.rs`: `MC-OBSERVED-RESUME-01`
- `crates/maelstrom-platform/src/calibration_runner.rs`: `CORE-CARD-TRIAL-REPLAY-A1`

Claude built everything that does not touch them in `crates/maelstrom-core/src/prediction_ledger.rs`
(tests: `crates/maelstrom-core/tests/prediction_ledger_tests.rs`). What remains is the calls.

## The two seams (all in `maelstrom_core::prediction_ledger`)

**Calibrate trial grading.** In `run-card`, before dispatch (near the `record_trial_outcome` call,
`deck_pipe_server.rs` ~3899 today):

1. Find the binding's `FunctionConditions` (the pack's `condition_mounts` via
   `function_conditions::decode_conditions`; match on `function == binding_key`).
2. `ledger.expect_trial(trial_id, conds.effect_predictions(horizon_ms, 0.8), now_ms, &tags)`.
   No conditions or no effects gives an empty expectation (`NoExpectation`). `AtCapacity` means:
   record the trial as inconclusive, never as a pass.
3. After the post-press frame, `ledger.tick(now, &tags, headroom)`, then
   `ledger.grade_trial(&expectation, &tick.resolved)`.
4. `grade.verdict.counts_as_pass(visual_passed)`: `None` (pending) is handled like the existing
   `verdict.inconclusive` branch (not counted); `Some(pass)` replaces `passed` in
   `record_trial_outcome`.
5. Put `grade` in the trial receipt JSON (`"expectation"`): the 5W1H+BDA Before (what was
   expected) and After (what happened). An extra `CardTrialReceipt` field, if wanted, is
   `#[serde(default)]` in `calibration_runner.rs`.

Effect: a binding is promoted to `Verified` only when the screen changed in the way the key
promises, not merely changed.

**Deck host tick.** In `step_skeleton` (~12471), after the rung scan, once per tick:

- `let tick = self.prediction_ledger.tick(now_ms, &self.skeleton_tags, headroom);`
  `headroom` is the spare share of the tick budget (`1 - elapsed / budget`, clamped 0..1).
- Add `"predictions": { "resolved": tick.resolved, "capacity": tick.capacity, "surprise": tick.surprise }`
  to the returned JSON.
- `tick.hold_recommended()` is a recommendation for the `DispatchSupervisor`: hold irreversible
  cards and re-observe. Wiring it into the supervisor is a separate, reviewed change.
- The ledger lives on the host (one per selected workspace; reset when the workspace changes).
  Predictors commit through `commit` / `expect_trial`; until real predictors are attached
  (Markov transitions, the combat win model), only Calibrate's key-effect predictions flow.

## Acceptance

- Mock-actuator `run-card` tests: an expected effect that never changes fails a trial the
  visual grader passed; a met expectation keeps the visual verdict; a pending one is not counted;
  a key with no effects is unchanged from today.
- `step_skeleton` output carries `predictions`; a workspace switch resets the ledger.
- No live input. Full gate before handing back.
