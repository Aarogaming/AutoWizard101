# CORE-AUTOFILL-01 — offline demo-to-skeleton Candidate generator

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed by local-agent under owner direction |
| Owner | local-agent |
| Mode | Offline stdlib tooling; no live interaction, no build slot |
| Depends on | `PROP-AUTOFILL-01`, offline half of `PROP-KNOWLEDGE-BIND-01` |
| Claim record | `docs/coordination/claims.json`, task_id `CORE-AUTOFILL-01` |

## Outcome and existing inputs

`tools/skeleton_autofill.py` reads a synchronized demonstration trace and an optional compiled knowledge snapshot and emits a Candidate patch JSON: control bindings, sensor specs, starter decks and entity/tool lookups. It never edits `games/*/manifest.json`, never dispatches input, and never emits `Verified`.

Existing inputs inspected: `MaelstromSessionRecorder.cs`, `crates/maelstrom-core/src/mimicry.rs`, `GameAdapterSkeleton.cs`, `GameAdapterRegistry.cs`, `tools/game_knowledge_index.py`, `tools/game_knowledge_db.py`, `tools/game_knowledge_query.py`, `tools/replay_scorecard.py`.

## Proposed file ownership

- `tools/skeleton_autofill.py`
- `tools/tests/test_skeleton_autofill.py`
- `docs/coordination/tasks/CORE-AUTOFILL-01.md`
- `docs/coordination/results/CORE-AUTOFILL-01.md`
- The claim entry for this task in `docs/coordination/claims.json`

Everything else is read-only. No manifest, C#, Rust, CLI, CI or dependency file is owned here.

## Scope and non-goals

Scope: offline schema validation, binding discovery from holds/clicks/labelled intents, sensor spec deduplication, repeated-sequence deck suggestions, and O(1) knowledge lookups for observed entities. All output entries are `Candidate` with `EmpiricalDemo` provenance.

Non-goals: no automatic promotion, no runtime consumer, no SQLite writing, no model inference, no live capture or input, no new production dependency, no build or full-suite run.

## Acceptance and checks

- `python -m unittest discover -s tools/tests -p test_skeleton_autofill.py` passes.
- `python -m compileall -q tools/skeleton_autofill.py tools/tests/test_skeleton_autofill.py` passes.
- `python -m black --check tools/skeleton_autofill.py tools/tests/test_skeleton_autofill.py` if available; report honestly if not.
- Board, claim-evidence, response-format and encoding checks pass after commit.
- Negative cases reject unknown event types, unknown sensor kinds, bad schema versions and non-object inputs.

## Status return

Exact changed paths, checks with observed output, evidence limits, integration request, and confirmation that no processes or desktop control remain active.
