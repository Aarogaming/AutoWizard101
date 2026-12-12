# G5 — Perception calibration + fixture tooling (rolling)

2026-11-23. DoD: versioned datasets (with negatives + unknowns) for objects/states/actions/
outcomes; per-class precision/recall harness on held-out games + conditions; tracking
confidence + recovery.

## What exists (live)
- Readers: `tools/w101_ui_tree.py`, `tools/w101_pose_reader.py`, `tools/w101_combat_reader.py`,
  `tools/w101_duel_reader.py`, `tools/w101_zone_reader.py` (pinned modules, hash-checked).
- Generic primitives: `tools/w101_ui_common.py`, `LocalVision.cs`, `CaptureOcrFeed.cs`,
  `VisualStateRecognizer.cs`, `w101_ui_catalog.py`.
- Fixture patterns: `tools/fixtures/game_packs/session.json` + `expected.json` (pack replay),
  `tools/fixtures/diego_observer/v1/manifest.json` (Diego vision).

## Gaps found (rolling)
| # | Gap | Recommendation |
| --- | --- | --- |
| Q1 | Per-game calibration params for readers (box/threshold) not tooled. | Versioned calibrator per game (e.g. `w101_calibrator_<game>.json`) + `check_calibration.py`. |
| Q2 | No independent negative/unknown dataset; AI-generated labels untested. | Build labeled dataset tool (capture + label by independent check); hold-out eval runner. |
| Q3 | Per-class P/R harness exists? `tools/tests/test_w101_*.py` cover regression, not P/R. | Add `tools/eval_reader_precision_recall.py` (offline). |

## Next (rolling)
- Q1 (calibrator skeleton) first.

## Claim(s)
- See docs/rolling-gap-task-list.md + follow-ups.

## Audit note (pass 167, 2026-11-25, checked against code; nothing run live)

**This is a stale planning note, not a status page.** Findings:

- **Wrong path.** `tools/fixtures/game_packs/expected.json` does not exist. `expected.json` is per pack: `tools/fixtures/game_packs/pet-dance/expected.json` and
  `tools/fixtures/game_packs/potion-motion/expected.json`.
- **Stale gaps table and "Next" line.** Q1, Q2 and Q3 now each have an artifact, with the limits recorded elsewhere: the Q1 calibrator skeleton is `tools/perception_calibrator.py`
  (see `G5_PERCEPTION_CALIBRATION_FIXTURE_TOOLING_Q1.md`); the Q2 starter dataset is 16 synthetic labels (see `G5_NEGATIVES_DATASET_START.md`); the Q3 P/R harness is
  `tools/eval_reader_precision_recall.py`, which answers Q3's "exists?" question. Q1 is not done: no `calib.json` exists for any game and no reader uses the calibrator.
- **Q1 names do not match what was built.** The recommended `w101_calibrator_<game>.json` and `check_calibration.py` do not exist; the skeleton reads `games/<id>/calib.json`.
- **"pinned modules, hash-checked" is true, but the pins live in C#, not in the readers.** The Python files contain no hash. The hosts pin them: `W101CombatRuntime.FieldReaderSha256`
  and `DuelReaderSha256`, `W101UiTreeOperation.PoseReaderSha256`, and a literal zone-reader SHA-256 in `W101UiTreeOperation.cs` and `W101LiveBattleVisit.cs`.
  (An earlier pass-167 draft read the absence of hashes in the Python files as "unsupported"; that was wrong and is withdrawn.) The pins were located, not re-verified against the
  current file digests, and `w101_ui_tree.py` was not rechecked.
- **Citation.** "See docs/rolling-gap-task-list.md" is not a claim ID. `docs/coordination/claims.json` has `G5_PRR_01` (Q3 harness) and `G5_NEGATIVES_DATASET_02` (Q2 dataset);
  no claim named `CORE-G5-PERCEPTION-CALIBRATION-01` was found anywhere under `docs/coordination`, so earlier notes citing it should not be read as a registered claim. The
  rolling list's G5 row is the current status.
- Verified true: all five readers and the five generic primitives named under "What exists" are present in the repo.
