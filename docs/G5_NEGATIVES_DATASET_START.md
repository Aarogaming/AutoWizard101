# G5 Q2 — Negative/unknown dataset start (G5, Q2). Rolling.

2026-11-23. DoD (from G5): "versioned datasets with negatives + unknowns for objects/states/actions/outcomes."

## State (live, this pass)
- Readers are read-only; calibration params are in `tools/perception_calibrator.py` (G5 Q1).
- Examples of the discipline used elsewhere: `tools/tests/test_game_knowledge_schema.py` (synthetic examples, "not new research"), `tools/fixtures/game_packs/session.json` + `expected.json` (fixtures + ordered proposals).

## Plan (start now)
- **Q2 (this pass):** define the negative/unknown *categories* (min label sets per domain) + an open capture-stub. Skeleton `tools/eval_reader_precision_recall.py` (Q3).
- **Q3 (next):** per-class precision/recall runner over fixtures (readers → states/objects) + held-out.

## Delivered (2026-11-24): starter dataset `tools/fixtures/reader_negatives/v1/`
Golden labels only (16 samples, 4/domain), **synthetic starter — not measured reader evidence**.
Predictions are filled from saved reader runs, then scored with `tools/eval_reader_precision_recall.py`.

| Domain | Positive labels (source vocabulary) | negative | unknown |
| --- | --- | --- | --- |
| states | menu, dialogue, nativeIdle, interactionPrompt (JobFactCatalog) | no stable UI state | loading/occluded |
| objects | diego, barrel, gobbler, pirate (diego_vision LABELS subset) | empty scene | below similarity threshold |
| actions | key-w, key-a, key-d, key-s (W101ActionProvider steering) | nothing sent (CanDispatch false) | no correlated receipt |
| outcomes | accepted, rejected (ActionReceipt.Sent) | no dispatch attempted | outcome_unknown, never inferred |

Discipline: `negative` = explicit absence; `unknown` = cannot be determined; never conflated,
and an abstention is a miss, never a false positive. Validated by
`tools/tests/test_reader_negatives_dataset.py` (4 tests). Grow the set from saved captures
per domain; keep versions immutable (v1, v2, ...).

## Claim(s)
- `G5_NEGATIVES_DATASET_02` (root): fixtures + test + this doc.
