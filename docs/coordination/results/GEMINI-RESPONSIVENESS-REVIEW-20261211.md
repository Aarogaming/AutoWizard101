# Gemini "human-grade responsiveness" suggestion, checked against the tree (2026-12-11)

The owner pasted a Gemini proposal (multi-rate clocks, delta-first ingestion, lead
compensation, speculative action bundles, minimum-jerk motion, a critically damped tracker)
and asked what applies. Claude compared each idea with the code. Numbers in the proposal
(240–500 Hz, 70–95 % static tiles, sub-2 ms micro-ticks, Core Ultra 9 / RTX 5070 Ti
throughput) are unmeasured here and are not adopted as facts.

| Idea | Already in the tree | Gap | Action |
| --- | --- | --- | --- |
| Multi-rate clock domains (L0 motor … L3 intent) | `OperationScheduler`, resident serve loop, `trajectory_streamer` stepping plans at host intervals; `PROP-LOOP-INTENT-ACT-01` proposes self-ticking while a goal is set | No fast motor tick separate from the perception tick | Part of the act-stage work (Codex host); not duplicated |
| Delta-first ingestion, tile masks | `delta_vision` (16×16 sector luma hysteresis gater, AER mode), `scene_diff_bgra` tile comparison, `multi_radix_frame` | — | Already done |
| SoA / seqlock banks, GPU preprocessing | `kinetic_bus` / `rtrb`, `binary_bus` | No GPU frame path | Belongs with OpenCode's Phase D trainer work; not started here |
| Lead compensation | `target_tracker::lead_position` (Kalman, capture-to-input latency), `gamer_cognition` IMM lead solver | The look command ignored moves already sent but not yet visible | **Built: `look_servo`** |
| Speculative "contingent action bundle" with a guard | `function_conditions` expected effects; `prediction_ledger::expect_trial` | Firing the pre-staged move on the guard is not built | Later, on top of the ledger |
| Minimum-jerk motion, Fitts's law | `kinematics` (WindMouse, minimum-jerk Bézier, Fitts timing, log-normal dwell), `wasd_modulator` (sigma-delta WASD) | Plans are precomputed; a target moving mid-plan restarts the plan | `look_servo` re-targets from the current rate for camera look |
| Critically damped tracker | none for relative look | Relative look was proportional and memoryless | **Built: `look_servo`** |

## What was built

`crates/maelstrom-core/src/look_servo.rs` (tests: `crates/maelstrom-core/tests/look_servo_tests.rs`),
with a caller `leaf_executor::servo_relative_look_dx` beside the plain conversion.

The issue it addresses: the act stage proposed in `PROP-LOOP-INTENT-ACT-01` turns the aim error
into mouse counts every tick with `steering_error_to_relative_look_dx`. With frames that arrive
33 ms late and moves that land 30 ms after sending (simulated), the plain loop re-corrects for
its own unseen moves and overshoots a 30° step past 45°. The servo subtracts unseen moves
(a Smith predictor), leads by the tracker's bearing rate, and eases with a critically damped,
rate- and acceleration-limited look; in the same simulation it peaks under 31° and is within
0.5° after one second, tracks a 20°/s target within 1° mean error (less than half the error
without lead), and decays to a stop within a second of losing the target.

Simulation only. The real latencies are per game and machine: `actuation_latency_ms` must be
measured in a Calibrate run before the servo replaces the plain conversion live.

## Handoff

Handed to Codex as [CORE-LOOK-SERVO-CAPTURE-TIME-01](../tasks/CORE-LOOK-SERVO-CAPTURE-TIME-01.md), together with the capture-clock fix
(`maelstrom_core::capture_clock`, `WgcFrame::host_capture`): `captured_ms` currently mixes the DWM
boot clock with the host clock, and tick readings are stamped at tick time, not capture time.

## Second paste: one master clock, "binary subtitles", game OCR, fused multimodal packet

| Idea | Already in the tree | Gap | Action |
| --- | --- | --- | --- |
| Stamp every stream at capture on one master clock | WGC frames carry DWM `SystemRelativeTime`; WASAPI loopback has QPC stamps | The host mixes that clock with its own and stamps tick readings at tick time | **Built `capture_clock`** (minimum-delay offset mapping); host adoption handed off above |
| Movie + metadata tracks (MKV/MP4, `.mcap`) | `recording_env` hash-pinned chunks, `replay_index` SQLite, `.mpck` evidence chains, Rerun `.rrd` references | No single seekable multi-track file | Not started: a container crate needs a 4-vector verdict; worth doing once streams share the clock |
| Live HUD of machine-side data | `overlay_renderer` / `overlay_window`, Studio panes | No memory-vs-OCR colour fusion | Later, after the W101 UI-tree provider lands |
| Fixed-HUD digit glyph matching | `position_hud` learns the Minecraft coordinate font from labelled frames, because WinRT misread the slashed 0 and read 108 as 18 | Minecraft-specific, labels came from a demonstration | Generalize: see next row |
| Memory/UI tree as ground truth that trains OCR | Detent rules allow reads; `w101_ui_tree_facts` (Codex, in progress) will read energy/gold/pips | Nothing paired a trusted value with the readers on the same frame | **Built `reader_scorecard`**: readers graded per fact against a trusted value on the same `frame_seq`; trust is the Wilson lower bound of precision (wrong reads count against, missing reads only lower coverage); matched pairs kept as labels with misreaders listed. Caller: `PositionReads::score_against`. Next: feed it from the W101 UI-tree facts once Codex lands them |
| Contrast/stroke preprocessing, upscaling small text | "offline contrast preprocessing" in the Settings OCR path | Not a shared stage | Fold into the generalized font reader |
| PARSeq / DBNet via `ort` | `ort` present; the ONNX decoder has no session runner yet | Runner and weights | In scope now that model use is endorsed; it competes as one more reader under the same scoring |
| Fused multimodal packet, modality dropout | OpenCode's Phase C/D `ShadowTickFrame` spec | — | Belongs to that lane; use `capture_clock` stamps as its master clock |
