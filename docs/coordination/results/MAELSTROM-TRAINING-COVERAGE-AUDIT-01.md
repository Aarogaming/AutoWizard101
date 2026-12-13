# Maelstrom training/tuning coverage audit — 2026-12-03

Status: **audit report only**. No source edit, build, dependency add, install, capture, input, live session or game action was performed. Prepared at HEAD `147f234f` under claim `CORE-TRAINING-COVERAGE-AUDIT-01`.

Sources: committed tools under `tools/`, fixture trees under `tools/fixtures/`, game packs under `games/`, and the qualification evidence in `docs/coordination/LIVE_QUALIFICATION_RECORD.md`. Local-only studies under `.local/` were read as cited evidence, not re-executed.

## 1. What "trained" means here

A surface is training-complete only when it has all five:

1. **Versioned corpus** with provenance, immutable hashes and declared training/calibration/held-out splits.
2. **Trainer/tuner** that produces versioned parameters or exemplars from that corpus.
3. **Holdout gate** with a stated success condition, evaluated on data the tuner never saw.
4. **Named workspace/docs** so another agent can reproduce the result.
5. **Promotion binding** into a pack/card/manifest with a fail-closed gate; a measured score is not authority.

Unit tests and synthetic pipe fixtures are necessary but do not satisfy this bar. `PROP-MODEL-HANDOFF-GATES-01` adds the same discipline to model handoffs: deterministic gates sit between candidate generation and promotion.

## 2. What already meets the bar (or nearly does)

| System | Corpus / split | Tuner / trainer | Holdout | Workspace docs | Remaining gap |
|---|---|---|---|---|---|
| Dodge policy and outcome learning | tools/fixtures/dodge-benchmark-*.json, whole-game seed splits, `.local/dodge-training/` studies | `tools/train_dodge_imitation.py`, `tools/train_dodge_survival.py`, `tools/train_dodge_action_advantage.py`, `tools/run_dodge_outcome_curriculum.py` | Reserved ten-seed final set; `tools/resume_dodge_validation.py` | `docs/DODGE_OFFLINE_LEARNING.md`, `docs/DODGE_ENDURANCE_TRAINING.md` | Still developer workflow, not an in-app training screen; no qualified real-time/desktop policy. |
| Combat coach / encounter holdout | encounter-holdout fixtures, `tools/fixtures/combat/`, `tools/fixtures/combat_ui/` | Evaluator/coach scoring, `--scorecard` with `--holdout`/`--promotion` | Installed encounter holdout PASS as an offline grader (`docs/coordination/LIVE_QUALIFICATION_RECORD.md`); zero independently labeled cases | `docs/COMBAT_DUELING_LOOP.md`, scorecard fixtures | Accuracy on real encounters remains unmeasured; coach weight changes are replay-scored, not live-qualified. |
| Card-image / vision recognition | `tools/export_vision_training_dataset.py` emits aligned `dataset.jsonl`; `tools/fixtures/conjuration_vision/`, `tools/fixtures/conjuration_observations/`, `tools/fixtures/reader_negatives/v1/` | `tools/recognition_pipeline.py`, `tools/feature_match_orb.py`, `tools/temporal_tracker.py` | `tools/fixtures/reader_negatives/v1/manifest.json`, calibration/held-out episode discipline in `docs/CONJURATION_CARD_COLLECTION.md` | `docs/CONJURATION_RECOGNITION.md`, `docs/CODEX_LIVE_HANDOFF_VISION_HUB.md` | Rust `combat_hand_vision` consumes frozen candidates; the training loop is mostly Python/`.local` and not a shipped workspace. |
| HUD / pose calibration | `games/w101/hud-calib.json`, `games/minecraft/hud-calib.json`, `games/w101/calib.json`, `games/minecraft/calib.json` | `tools/perception_calibrator.py` strict loader, `tools/turn_calibration.py`, `tools/skull_riders_motion_calibration.py` | `crates/maelstrom-platform/src/adapter_sensors.rs` tests against recorded live globe centers; G5 P/R harness | `docs/G5_PERCEPTION_CALIBRATION_FIXTURE_TOOLING.md`, `docs/coordination/LIVE_QUALIFICATION_PLAYBOOK.md` | Docs still say no calib.json exists and no reader uses it; `tools/w101_pose_reader.py` now calls `load_calib`. `P1-REV3-GLOBES` still FAIL for ROI geometry. |
| Signal drills / target practice | `tools/fixtures/target-practice/BENCHMARK.md`, skins/scales/seeds | `tools/fixtures/target-practice/drill_benchmark.py`, `tools/fixtures/target-practice/soak_report.py` | Multi-hour soak, seeded skin matrix | `tools/fixtures/target-practice/BENCHMARK.md` and benchmark docs | Fixture coordinator is Python/C#/JS; Rust evaluator qualified, but no generic trainer workspace. |

## 3. Gaps — surfaces with code but no dedicated training workspace

Ranked by ROI. "Evidence today" is what exists instead of training.

| # | Surface | Evidence today | Missing training asset | Bounded next slice |
|---|---|---|---|---|
| 1 | **HUD sensor ROIs / resource globes** (`crates/maelstrom-platform/src/adapter_sensors.rs`, `evaluate-sensors`, `FoveatedSensorSupervisor`) | One hud-calib.json and a regression test for recorded globe centres; `P1-REV3-GLOBES` FAIL (background in health rect, mana rect misses globe) | Labelled corpus across lighting, low HP, DPI, scale and HDR; tuner that proposes ROI rects from exact sensor frames; held-out frame gate that returns `Unknown` rather than zero | Small: export bounded crops from the exact sensor frame, label orb centres, fit ROI rects, write hud-calib.json candidates through `crates/maelstrom-core/src/virtual_patch.rs`, replay holdout. |
| 2 | **Quest text, arrow and planner** (`crates/maelstrom-w101/src/quest_interpreter.rs`, `crates/maelstrom-w101/src/navigation_conductor.rs`, `w101-fetch-quest-plan-step`) | Synthetic seven-tick traces, recorded journal replay, offline obstacle/yaw fixtures; WASM guard found a JSON-whitespace safety bug | Versioned corpus of tracker phrasings, arrow images across zones/DPI/builds, and journal/stage IDs; tuner for thresholds and accept policy; held-out generalization gate | Small–medium: corpus + arrow annotator + parity against C# detector, then a held-out quest-text set. Feeds `PROP-W101-FETCH-QUEST-LOOP-01` F1/F2. |
| 3 | **Navigation / yaw / clearance** (`PurePursuit`, costmap, `body_yaw`, `moving_yaw`, `recorded_yaw`) | `.local/seeded-obstacle-course` fixtures and offline results; stale-clearance latency FAIL; moving-yaw MIXED on hard texture | Tracked corpus with camera/lighting/texture/latency variants; tuner for lookahead, heading deadband and clearance expiry; holdout with independently labelled turns | Medium: promote the seeded course into a versioned workspace, add fresh holdouts, tune thresholds, wire a `NeedsRecheck` verdict on stale clearance. |
| 4 | **UI/menu/screen-state recognition** (`ui-menu-traverse`, `NormalizedScreenState`, `MenuGraphSpec`, `W101MenuRecognition`) | Synthetic pipe tests and menu-map docs | Labelled menu/control corpus across DPI, scale, build and language; tuner for widget boundaries and graph hops; holdout for ambiguous menus | Medium: dataset + annotator + offline graph replay; do not promote to input authority. |
| 5 | **Multiradix projection / Haar / codecs** (`crates/maelstrom-core/src/multi_radix_frame.rs`, Studio 64×64 painter, FFI summary) | Property tests (1,000 trials), Kani harnesses, FFI ABI parity; no real-frame corpus | Real-frame projection corpus, threshold tuner for RO dirty cells and Haar energy, holdout for FFI/Studio render parity | Medium: reuse D1 capture feed; store frames + expected cells; assert zero actuation authority. |
| 6 | **Per-game audio cue latency** (`crates/maelstrom-platform/src/wasapi_loopback.rs`, `crates/maelstrom-w101/src/audio_cue.rs`, Goertzel) | Offline cue tests; `AUD-01` was the C# diagnostic | Recorded per-game PCM corpus with labelled cue onsets and AV timestamps; tuner for band thresholds/debounce; held-out cue latency gate | Small: export bounded PCM clips, label onsets, fit thresholds, replay holdout. |
| 7 | **Combat/duel/pose/identity decoders** (`crates/maelstrom-w101/src/memory_decoders.rs`) | Unit decoders with sparse mocks; hand-reviewed offset profiles and `hypothesis_ledger` | Labelled multi-build memory snapshots with expected fields; tuner/verifier for offset profiles; holdout per build | Medium: capture reviewed snapshots, bind to build fingerprint, replay decoder against them; pairs with `PROP-W101-BUILD-REALIGN-01`. |
| 8 | **Ternary HDC / Tsetlin / intelligence ladder** (`crates/maelstrom-core/src/ternary_hdc.rs`, `crates/maelstrom-core/src/intelligence_ladder.rs`) | Property/fuzz tests, advisory candidate-fact role | Training corpus and promotion thresholds; held-out false-admission tests | Small–medium: offline corpus from recorded traces, score with `replay_scorecard`, keep advisory-only. |
| 9 | **Scheduler/actuation safety thresholds** (`crates/maelstrom-platform/src/input_lease.rs`, `crates/maelstrom-core/src/dispatch_supervisor.rs`, MJT/AIMD, 3 s quiet resume) | Deterministic state-machine tests, fixture-conditioned dispatch | Recorded interruption corpus: focus loss, loading, mouse movement, takeover, crash/restart; tuner for quiet windows and recovery holds; live holdout | Medium: log receipts into a versioned corpus, replay through `DispatchSupervisor`, keep owner scopes for live checks. |
| 10 | **Conformal drift / replay scorecard calibration** (`crates/maelstrom-core/src/conformal_drift.rs`, `crates/maelstrom-core/src/replay_scorecard.rs`) | One scorecard baseline fixture and offline nominal/drift streams | Persistent residual corpus from real patch events and replay episodes; calibration tuner; holdout drift events | Small: record calibration residuals with source hashes, replay drift holdout, bind verdicts to cards. |
| 11 | **Adapter sensor template matching / ZNCC** (`crates/maelstrom-reflex/src/template_finder.rs`, `FoveatedSensorSupervisor`) | Synthetic PNG fixtures | Cross-condition exemplar corpus like card-image recognition; tuner for thresholds; holdout across lighting/scale | Small: reuse the vision dataset exporter for sensor exemplars. |
| 12 | **Pet Dance / Fairgrounds Rust recognition** (`evaluate_dance_game_exit`, Fairgrounds vision) | Teacher assets and Python calibration docs; Rust E2E is synthetic | Rust-side labelled corpus and holdout for scene/phase/energy cues | Medium: export from reviewed teacher frames, bind to pack revision. |

Non-gaps worth noting: hook-signature profiles and hypotheses have a review/holdout discipline through `crates/maelstrom-platform/src/client_preflight.rs` and `crates/maelstrom-core/src/hypothesis_ledger.rs`; that is inspection work rather than ML training, and `PROP-W101-BUILD-REALIGN-01` covers its detection ledger.

## 4. Recommended ordering

Take #1 → #2 → #3 first. All three have existing failing or mixed live evidence, feed the highest-priority Observe and fetch-quest gates from `MAELSTROM-HIGH-PRIORITY-ROI-AUDIT-01`, and can be built with existing dependencies and offline corpora. #5 follows the first real-frame pipeline; #4, #6 and #11 can reuse the vision/audio dataset exporters. #9 needs live logs but no new authority until an owner-scoped window exists. None of these should promote a learned value into `Verified` automatically.

## 5. Cross-cutting requirement

Every new corpus must record source hash, retrieval/observation time, build fingerprint, viewport/DPI, schema version and split. Every tuner must emit a candidate parameter set through `crates/maelstrom-core/src/virtual_patch.rs` with a digest, and every holdout must produce a receipt before the parameter set can be pinned into games/<slug>/hud-calib.json, a deck or a manifest. This is the same Candidate → review → Verified discipline already used for packs.

## What this evidence does not prove

This is a static inventory at `147f234f`; `.local` studies were read as cited receipts, not re-executed. It does not prove that a dedicated training workspace would improve any measured outcome, that current thresholds are wrong, or that live qualification would pass. No build, test, capture, input, install or game action was run for this audit.
