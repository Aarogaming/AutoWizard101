# Handoff to Codex (live scope, to paste when pasting is possible) — 2026-11-25

Codex: W101/Maelstrom live work is the remaining scope; root does not do live client sessions
(coordinator owns the live slot, AGENTS.md). Check `docs/rolling-gap-task-list.md` for current status.

## What root owns offline (all committed, 2026-11-25) — see rolling list
- G10: `W101PackAdapterOperation.Submit(scheduler, IGameAdapter, binder)` (shared scheduler binding).
- G11 offline slice: `tools/pack_authoring_flow.py` (guide/new/check) + `docs/AUTHORING_FLOW.md`.
- G12: `tools/catalog_parity_map.py` v2 (derived 29 IDs / 25 aliases / 2 unwired circuit tools).
- G5-Q2 dataset v1: `tools/fixtures/reader_negatives/v1/` (synthetic golden labels, 4/domain).
- Tools: Diego fixtures + pet-dance audio run in `.local/envs/dance` (PIL+cv2+numpy).
- G11 follow-up (this pass): committed other agent's gate-script rewrite (`44b6374`), tests 4/4.
- Open offline: G5 calib params + negative growth (needs G6 live), G11 packaging additions to
  `scripts/build_desktop.ps1` (file is another agent's in-progress work).

## Codex — live items (in ROI order)

### 1. G6 reaction-latency live runs (higher ROI)
State: spec `docs/W101_REACTION_LATENCY_HARNESS.md` (audited as a design sketch); driver
`tools/measure_reaction_latency.py` is a stub (receipts carry `mode=offline_stub_not_a_measurement`,
7 tests `tools/tests/test_measure_reaction_latency.py`). **No live receipt exists yet.**
Steps: extend the driver per the spec to inject real per-cycle functions
(perception→decision→dispatch→observe) and run with `--target <Dodge or Reflex window> --runs N`
(owner scope: target identity, cancellation, countdown, cleanup). If you start, first wire the driver,
run the offline smoke test, then claim + evidence per relay rule 7. If wiring stalls, report the
block on this handoff (root decides next). Note: G6 also feeds `tools/perception_calibrator.py`
(G5 Q1) — record p50/p95/p99/worst; params fill later.

### 2. G9 second-game proof on Dodge (same contract)
Plan doc `docs/G9_SECOND_GAME_PROOF_START_DODGE.md` (audited: attach to Dodge, validate one bounded
pack action, then the DoD). Known constraints today: `W101Adapter.Attach` requires
`WizardGraphicalClient` (cannot attach to Dodge), and `W101PackAdapterOperation.Submit` runs
`WritesGame:false` (no lease). Root does not own widening the W101 adapter to another game — flag
to root/coordinator first; do not guess.

### 3. Codex, if you take live scope generally
Live items (read-only, R0, per W101_CLIENT_SIDE_EXCEPTION_20261110.md; coordinator gates):
- 1 (above): G6 driver extension + live latency runs.
- 2 (above): G9 Dodge proof.
Claims of yours are at `docs/coordination/claims.json`; when done, claim + evidence per relay
rule 7 (command, exit code, log path, hashes).
