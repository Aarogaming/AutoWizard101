# REPLAY-SCORECARD-01 — replay evidence quality gate

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed on branch `maelstrom/replay-scorecard`; pending coordinator integration |
| Owner | `opencode` support lane |
| Mode | Lightweight offline Python; no live interaction |
| Depends on | None; optional future input from Codex offline decision replay |

Read [the collaboration contract](../EXTERNAL_AGENT_GUIDE.md) and root `AGENTS.md`.
The user and coordinator's explicit instructions determine authorization. This
brief does not authorize new services, dependencies or game actions.

## Outcome and existing inputs

Deliver one standalone offline validator that decides whether a saved decision
replay report has enough labeled evidence to be scored. It does not replay
decisions, generate actions, train weights, or modify any game adapter.

Existing related work is read-only context:

- `tools/eval_reader_precision_recall.py` — reader label scoring with unscored
  handling; actively owned by `G5_PRR_01`.
- `crates/maelstrom-core/src/decision_record.rs` — pure decision-record schema;
  currently dirty in the shared integration checkout.
- `tools/compare_wsl_dodge_runs.py` — Dodge-specific decision-record validation.

Those files are not owned or imported by this task. The validator defines a
small canonical report schema and uses only the Python standard library.

## Proposed file ownership

Exact owned paths:

- `docs/coordination/tasks/REPLAY-SCORECARD-01.md`
- `tools/replay_scorecard.py`
- `tools/tests/test_replay_scorecard.py`
- `docs/coordination/results/REPLAY-SCORECARD-01.md`

Everything else is read-only. Active neighboring owners to avoid:

- `G5_PRR_01` — `tools/eval_reader_precision_recall.py`
- `RUN-SLO-CANARY-01` — `tools/run_slo.py`
- `G6_DRIVER_REAL_01` — `tools/measure_reaction_latency.py`
- Gemini — cross-game mimicry and adapter manifest paths
- Codex — offline decision replay and private worktrees
- Coordinator — `docs/coordination/claims.json` and `workstreams.json`

## Scope and non-goals

The validator consumes a `replay-scorecard-v1` JSON object:

```json
{
  "schemaVersion": "replay-scorecard-v1",
  "source": "optional label",
  "snapshotRevision": "string or null",
  "packRevision": "string or null",
  "cases": []
}
```

Each case has:

```json
{
  "id": "case-001",
  "encounterId": "twoface-01",
  "expectedAction": "fire-dragon | power-link | null",
  "recommendedAction": "fire-dragon | power-link | null",
  "actualAction": "fire-dragon | null",
  "override": false,
  "outcome": "verified | unknown | failed | n/a",
  "counterfactual": false
}
```

Semantics:

- Missing `expectedAction` means unscored.
- Explicit `expectedAction: null` means the correct action was to withhold.
- `recommendedAction: null` means the system withheld.
- Counterfactual cases are counted separately and never treated as observed
  actions or verified outcomes.
- `outcome: verified` requires a non-null `actualAction`.

Outputs are stdout JSON only. There are no report writes and no overwrite
policy to manage. Exit codes are `0` for `PASS`, `1` for `HOLD`, and `2` for
`INVALID`.

Non-goals:

- live input, capture, OCR, gameplay, installation or network access;
- replay execution;
- model training or weight changes;
- policy promotion;
- modifying neighboring replay or PRR tools.

## Acceptance and checks

Positive cases:

- Labeled observed cases at or above all thresholds produce `PASS`.
- Correct withheld recommendations (`expectedAction` and `recommendedAction`
  both `null`) count as `withheldCorrect`.

Negative cases:

- Wrong recommendations count as `wrong`.
- Withholding when an action was expected counts as `withheldWrong`.
- All-unlabeled reports are `HOLD`, never `PASS`.

Uncertainty cases:

- Missing `expectedAction` counts as unscored.
- `outcome: unknown` counts under `unknownOutcomes` and is not verified.
- Counterfactual alternatives never count as verified outcomes.
- Malformed reports are `INVALID` with exit code `2`.

Commands:

```powershell
python -m unittest discover -s tools/tests -p test_replay_scorecard.py
python -m black --check tools/replay_scorecard.py tools/tests/test_replay_scorecard.py
python -m compileall -q tools/replay_scorecard.py tools/tests/test_replay_scorecard.py
python tools/check_text_encoding.py --quiet
```

Do not run board/claim gates while the shared registry is owned by another lane.
Source revision, runtime qualification and release state remain separate: this
task proves schema validation only.

## Status return

Report exact changed paths, checks, evidence limits, and integration request.
Confirm no processes or desktop control remain active. Do not edit central
status outside the owned paths.
