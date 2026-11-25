# Live scope handoff — 2026-11-25

Claude: W101/Maelstrom live work is the remaining scope; root does not do live client sessions
(coordinator owns the live slot, AGENTS.md). Check `docs/rolling-gap-task-list.md` for current status.
(The prior Codex-facing version of this note is in git history.)

## What root owns offline (all committed, 2026-11-25) — see rolling list
- G10: `W101PackAdapterOperation.Submit(scheduler, IGameAdapter, binder)` (shared scheduler binding).
- G11 offline slice: `tools/pack_authoring_flow.py` (guide/new/check) + `docs/AUTHORING_FLOW.md`.
- G12: `tools/catalog_parity_map.py` v2 (derived 29 IDs / 25 aliases / 2 unwired circuit tools).
- G5-Q2 dataset v1: `tools/fixtures/reader_negatives/v1/` (synthetic golden labels, 4/domain).
- Tools: Diego fixtures + pet-dance audio run in `.local/envs/dance` (PIL+cv2+numpy).
- G11 follow-up (this pass): committed other agent's gate-script rewrite (`44b6374`), tests 4/4.
- Open offline: G5 calib params + negative growth (needs G6 live), G11 packaging additions to
  `scripts/build_desktop.ps1` (file is another agent's in-progress work).

## Claude — live items (ROI order, live-scope)

### 1. G6 reaction-latency live runs (higher ROI)
State 2026-11-25: the driver is now a REAL offline pipeline
(`tools/measure_reaction_latency.py --pack <pack_dir> --session <session.json>`, `mode=offline`,
perception/decision/observe via `tools/evaluate_game_pack.evaluate`; smoke without `--pack` is
`mode=offline_smoke`). 9/9 stdlib tests. A LIVE run still needs the four per-cycle functions
injected (dispatch has no Python surface; native `W101ActionProvider`/`DesktopInputActuator` is the
live path) plus the owner's bounded scope: target identity, cancellation, countdown, cleanup. If you
start, claim + evidence per relay rule 7; if the injection stalls, report the block back to root.

### 2. G9 second-game proof on Dodge (same contract)
Plan doc `docs/G9_SECOND_GAME_PROOF_START_DODGE.md` (audited: attach to Dodge, validate one bounded
pack action, then the DoD). Known constraints today: `W101Adapter.Attach` requires
`WizardGraphicalClient` (cannot attach to Dodge), and `W101PackAdapterOperation.Submit` runs
`WritesGame:false` (no lease). Root does not own widening the W101 adapter to another game — flag
to root/coordinator first; do not guess.

### 3. Claude, if you take the live scope generally
Live items (read-only, R0, per W101_CLIENT_SIDE_EXCEPTION_20261110.md; coordinator gates):
- 1 (above): G6 driver extension + live latency runs.
- 2 (above): G9 Dodge proof.
Claims of yours are at `docs/coordination/claims.json`; when done, claim + evidence per relay
rule 7 (command, exit code, log path, hashes).
