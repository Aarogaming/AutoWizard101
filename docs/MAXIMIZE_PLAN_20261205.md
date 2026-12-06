# Maximizing what Maelstrom already has (plan, 2026-12-05)

Status: **plan, not evidence.** Built from a read-only audit (callers found by grep) and code reading.
Nothing here was benchmarked, and "has a caller" never means "improves an outcome". Everything stays
offline and read-only; live-gated items remain held under `AGENTS.md`.

## Problem

Most advanced modules have exactly one real consumer, a JSON command in `deck_pipe_server.rs`. The
Wizard101 engine's decision loop does not call them, and nothing connects them to each other, so
nothing compounds. The multi-radix shared frame (`multi_radix_frame.rs`) is the natural common
ground: one 64x64 frame with a read-only truth plane, ternary planes, a 64-slot gated proposal
plane and a ViT-patch-aligned canvas. Until now only hand-written `ro_updates` ever filled it.

## Phase 1 - connect

1. Land every module that has an offline caller (core, reflex, platform and navigation commands) and
   shrink `unused_modules.txt` with each.
2. Sensor adapter (`frame_sensors.rs`): one fixed cell address and radix per reading, written only
   through the Ring-0 truth writer; out-of-range values clamped and counted; proposal slots untouched.
3. Replay harness (`replay_harness.rs`, `--replay-trace`): a recorded trace runs through the adapter,
   the wake gate and failure diagnosis; two runs must agree or the command fails.

## Phase 2 - real recorded data

- A Rust recorder (no new Python or C#) that turns existing session files into harness traces.
- Golden tests feeding recorded BGRA frames through `project_patch_aligned_rgba`,
  `project_bgra_to_64x64_luma` and `diff_grid_roi_cells`, none of which has a caller today.

## Phase 3 - add stages to the harness, one at a time

1. Ternary screen classifier (`OnlineTernarySom`) plus drift scoring across a session.
2. `optical_flow` as the frozen/loading signal.
3. Supervisor scan and failure diagnosis, feeding `causal_dag` edges and `hypothesis_ledger` entries.
4. `goap` plan preview against the engine's real routine, as a dry check only.

Each stage is added only if it changes a harness outcome; a stage that never does is a candidate to
stay unwired rather than be forced in.

## Phase 4 - VLM fallback

- Compile in `observed_control` and `menu_vlm` (neither is declared in `lib.rs` today).
- The frame's wake flag triggers a replay-only transcription; results return through the gated
  proposal slots. Test against a fake endpoint before any real model.

## Measure before trusting

- `simd_hdc` against the scalar `dot_zero_multiply`.
- Multi-radix canvas against a plain screenshot as model input, on the same recorded frames.
- Per-frame cost of any helper before it is called per frame.

## Boundaries and risks

- Offline only; no input dispatch, capture or network. The live-gated items stay held.
- Many modules may have one caller because the engine does not need them. The harness exists to
  show which ones change an outcome.
- Findings not yet verified by running: whether the deck-pipe per-tick commands run in real play.
