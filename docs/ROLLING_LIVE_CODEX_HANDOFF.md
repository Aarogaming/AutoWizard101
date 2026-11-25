# Handoff to Codex (live scope, to paste when pasting is possible)

Codex: the W101/Maelstrom rolling-gap work is offloaded; live work is the remaining scope. Root
is not doing live client sessions here (coordinator owns the live slot; see AGENTS.md).

## What root owns (offline, all committed) — rolling list `docs/rolling-gap-task-list.md`
Done: G1, G2, G3, G4, G5-Q1/Q2/Q3, G6 spec+driver, G7, G8, G10, G12, G9 start doc. Open: Tools.

## Codex, if you take live scope
Live items (read-only, R0, per W101_CLIENT_SIDE_EXCEPTION_20261110.md; coordinator gates):
1. **G6 reaction-latency driver runs** — `tools/measure_reaction_latency.py --target <Dodge or Reflex window> --runs N` (needs owner scope: target identity, cancellation, countdown, cleanup). Drives the G5 calibrator (`tools/perception_calibrator.py`).
2. **G9 second-game proof on Dodge** — plan doc `docs/G9_SECOND_GAME_PROOF_START_DODGE.md`: attach `W101Adapter` to Dodge, validate a bounded pack action via `W101PackAdapterOperation.RunOnceAsync`, then (DoD) the pack+adapter through the shared contract and retire the parallel Dodge controller (DodgeLiveRun/LivePack/InputPulse).
3. **Diego fixtures env** — `tools/build_diego_fixtures.py` needs an env with `PIL` (currently: `No module named 'PIL'` in the default python); wire to the isolated envs if any, or import without PIL.

Claims of yours are at `docs/coordination/claims.json` (rolling-family); when done, claim + evidence per relay rule 7 (command, exit code, log path, hashes).
