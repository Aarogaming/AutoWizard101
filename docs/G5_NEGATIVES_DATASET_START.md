# G5 Q2 — Negative/unknown dataset start (G5, Q2). Rolling.

2026-11-23. DoD (from G5): "versioned datasets with negatives + unknowns for objects/states/actions/outcomes."

## State (live, this pass)
- Readers are read-only; calibration params are in `tools/perception_calibrator.py` (G5 Q1).
- Examples of the discipline used elsewhere: `tools/tests/test_game_knowledge_schema.py` (synthetic examples, "not new research"), `tools/fixtures/game_packs/session.json` + `expected.json` (fixtures + ordered proposals).

## Plan (start now)
- **Q2 (this pass):** define the negative/unknown *categories* (min label sets per domain) + an open capture-stub. Skeleton `tools/eval_reader_precision_recall.py` (Q3).
- **Q3 (next):** per-class precision/recall runner over fixtures (readers → states/objects) + held-out.

## Claim(s)
- New claim on this doc when started.
