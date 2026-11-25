# Handoff to Codex (live scope, to paste when pasting is possible)

Codex: the W101/Maelstrom rolling-gap work is offloaded; live work is the remaining scope. Root
is not doing live client sessions here (coordinator owns the live slot; see AGENTS.md).

## What root owns (offline, all committed) — rolling list `docs/rolling-gap-task-list.md`
Done: G1, G2, G3, G4 (facade incl. `Target`/`IsTargetCurrent`), G5-Q1/Q2/Q3 (P/R harness), G6 spec+driver,
G7, G8, G10 (**scheduler binding**: `W101PackAdapterOperation.Submit(scheduler, IGameAdapter, binder)`),
G12 (derived parity map), Tools (Diego fixtures + pet-dance audio run in `.local/envs/dance`), G9 start doc.
Open offline: G5 calib params + negative datasets (fill from G6 runs), G11 authoring flow + packaging.

## Codex, if you take live scope
Live items (read-only, R0, per W101_CLIENT_SIDE_EXCEPTION_20261110.md; coordinator gates):
1. **G6 reaction-latency driver runs** — `tools/measure_reaction_latency.py --target <Dodge or Reflex window> --runs N` (needs owner scope: target identity, cancellation, countdown, cleanup). Drives the G5 calibrator (`tools/perception_calibrator.py`); score reader outputs with `tools/eval_reader_precision_recall.py`.
2. **G9 second-game proof on Dodge** — plan doc `docs/G9_SECOND_GAME_PROOF_START_DODGE.md`: attach `W101Adapter` to Dodge, validate a bounded pack action via `W101PackAdapterOperation.Submit(ApplicationOperations.For(dataRoot), adapter, binder)` (shared scheduler; `RunOnceAsync` remains the offline one-shot), then (DoD) the pack+adapter through the shared contract and retire the parallel Dodge controller (DodgeLiveRun/LivePack/InputPulse).
3. ~~Diego fixtures env~~ — resolved: use `.local/envs/dance/Scripts/python.exe` (PIL+cv2+numpy); committed fixtures stay pinned.

Claims of yours are at `docs/coordination/claims.json` (rolling-family); when done, claim + evidence per relay rule 7 (command, exit code, log path, hashes).
