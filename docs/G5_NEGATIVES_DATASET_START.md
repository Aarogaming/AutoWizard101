# G5 Q2 — Negative/unknown dataset start (G5, Q2). Rolling.

2026-11-23. DoD (from G5): "versioned datasets with negatives + unknowns for objects/states/actions/outcomes."

## State (live, this pass)
- Readers are read-only; calibration params are in `tools/perception_calibrator.py` (G5 Q1).
- Examples of the discipline used elsewhere: `tools/tests/test_game_knowledge_schema.py` (synthetic examples, "not new research"), `tools/fixtures/game_packs/session.json` + per-pack `expected.json` (e.g. `tools/fixtures/game_packs/pet-dance/expected.json`; there is no `expected.json` directly under `game_packs/`) (fixtures + ordered proposals).

## Plan (historical; both steps now exist, see "Delivered")
- **Q2:** define the negative/unknown *categories* (min label sets per domain) + an open capture-stub.
- **Q3:** per-class precision/recall runner: `tools/eval_reader_precision_recall.py` exists with 7 tests (pass). No held-out split exists yet.

## Delivered (2026-11-24): starter dataset `tools/fixtures/reader_negatives/v1/`
Golden labels only (16 samples, 4/domain), **synthetic starter — not measured reader evidence**.
The intent is that predictions get filled in from saved reader runs and scored with `tools/eval_reader_precision_recall.py`.
**Not done (checked 2026-11-25):** nothing in the repo produces predictions for these 16 samples, and no reader has been run against them. The
only scoring so far is the test's synthetic all-correct (precision and recall 1.0) and all-abstain (recall 0.0) cases, which check the harness,
not any reader. Each sample is a one-line label with no frame, state record or capture behind it, so it cannot yet be fed to a real reader.

| Domain | Positive labels (source vocabulary) | negative | unknown |
| --- | --- | --- | --- |
| states | menu, dialogue, nativeIdle, interactionPrompt (JobFactCatalog) | no stable UI state | loading/occluded |
| objects | diego, barrel, gobbler, pirate (diego_vision LABELS subset) | empty scene | below similarity threshold |
| actions | key-w, key-a, key-d, key-s (W101ActionProvider steering) | nothing sent (CanDispatch false) | no correlated receipt |
| outcomes | accepted, rejected (ActionReceipt.Sent) | no dispatch attempted | outcome_unknown, never inferred |

Caveat on the `outcomes` domain: `ActionReceipt.Sent` (set from the actuator's `Accepted`) says the dispatch was accepted or refused, not that the
game responded. So `accepted`/`rejected` here are dispatch-receipt labels, not verified game outcomes; a verified outcome needs an independent observation.
The `key-*` labels are this dataset's own naming; `W101ActionProvider` takes the plain key letters W/A/D/S.

Discipline: `negative` = explicit absence; `unknown` = cannot be determined; never conflated,
and an abstention is a miss, never a false positive. Validated by
`tools/tests/test_reader_negatives_dataset.py` (4 tests). Grow the set from saved captures
per domain; keep versions immutable (v1, v2, ...).

## Claim(s)
- `G5_NEGATIVES_DATASET_02` (root): fixtures + test + this doc.
