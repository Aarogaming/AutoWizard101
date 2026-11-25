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
