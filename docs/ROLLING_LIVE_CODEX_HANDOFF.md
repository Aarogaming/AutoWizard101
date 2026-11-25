# Handoff to Codex (live scope, to paste when pasting is possible)

> **DRAFT — audit correction, 2026-11-25 (pass 164). Do not act on the live items below as written.** Checked against code (nothing run live):
> - **"Done: G1-G12" is overstated.** See the corrected status in `docs/rolling-gap-task-list.md`: G2, G3, G4, G10, G12 are partial, G5 is a skeleton plus synthetic data, G9 is not started.
> - **Item 1's driver is not a live driver.** `tools/measure_reaction_latency.py` ignores the target: `run_all` feeds `run_cycle` stub lambdas (perception returns `{}`, dispatch does
>   nothing, observation returns `{"status": "offline-smoke"}`) for any `--target`. It opens no window, takes no identity, countdown, cancellation or cleanup, and does not import
>   `perception_calibrator.py`. A "live run" would write receipts of stub timings, which must not be read as reaction latency. (Pass 165: every receipt and the summary are now
>   labelled `mode: offline_stub_not_a_measurement`, a stderr warning is printed, and `tools/tests/test_measure_reaction_latency.py` has 7 tests; the driver is still a stub.)
> - **Item 2 cannot work.** `W101Adapter.Attach` rejects any process that is not `WizardGraphicalClient`, so it cannot attach to Dodge, and `W101PackAdapterOperation` submits with
>   `WritesGame=false` (no input lease, dispatch rejected). See the audit note in `docs/G9_SECOND_GAME_PROOF_START_DODGE.md`. `ApplicationOperations.For(dataRoot)` does exist.
> - **The authority cited does not cover Dodge.** `W101_CLIENT_SIDE_EXCEPTION_20261110.md` and `AGENTS.md` never mention Dodge or Godot; the exception is written for Wizard101. Any
>   live Dodge session still needs the coordinator's explicit scope and the owner's current authorization.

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
