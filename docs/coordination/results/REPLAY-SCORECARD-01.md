# REPLAY-SCORECARD-01 — replay evidence quality gate

Support lane result for branch `maelstrom/replay-scorecard`. This is an offline
schema validator only. It did not execute a replay, train or promote weights,
attach to a client, capture a frame, send input, or qualify gameplay.

## Deliverable

Added `tools/replay_scorecard.py`, a stdlib-only CLI that consumes a
`replay-scorecard-v1` JSON report and emits stdout JSON:

- `PASS` with exit code `0`
- `HOLD` with exit code `1`
- `INVALID` with exit code `2`

The validator reports:

- total, observed, scored, unscored and counterfactual case counts;
- labeled coverage and labeled-case accuracy;
- distinct observed encounter count;
- wrong choices and correct/incorrect withheld recommendations;
- overrides, missing actual actions and outcome counts;
- snapshot/pack revisions and provenance completeness.

Schema rules enforced:

- missing `expectedAction` is unscored;
- explicit `expectedAction: null` means withholding was expected;
- counterfactual cases never count as observed or verified outcomes;
- `outcome: verified` requires a non-null `actualAction`;
- duplicate case IDs, malformed types, empty case arrays and wrong schema
  versions are invalid.

No report files are written or overwritten.

## Changed paths

- `docs/coordination/claims.json` — added active claim `REPLAY-SCORECARD-01`.
- `docs/coordination/tasks/REPLAY-SCORECARD-01.md` — bounded task brief.
- `tools/replay_scorecard.py` — validator CLI.
- `tools/tests/test_replay_scorecard.py` — nine offline tests.
- `docs/coordination/results/REPLAY-SCORECARD-01.md` — this result note.

## Checks

Observed in this worktree:

```text
python -m unittest discover -s tools/tests -p test_replay_scorecard.py -v
Ran 9 tests in 0.166s — OK

python -m black tools/replay_scorecard.py tools/tests/test_replay_scorecard.py
2 files reformatted

python -m black --check tools/replay_scorecard.py tools/tests/test_replay_scorecard.py
2 files would be left unchanged

python -m compileall -q tools/replay_scorecard.py tools/tests/test_replay_scorecard.py
exit 0

python tools/check_text_encoding.py --quiet
text-encoding check: 0 violation(s), 0 excluded file(s)

python tools/check_response_format.py --strict
Response format check: 2 marked file(s), 0 warning(s)

python tools/check_project_board.py --allow-missing-local --strict-claims
Project board valid: 30 workstreams; evidence paths and dependency graph checked.

python tools/check_claim_evidence.py --strict
Claim evidence check: 0 warning(s), 0 new registry violation(s), 0 stale baseline entr(ies)
```

The initial black check failed and the two owned Python files were reformatted;
all checks above then passed.

## Evidence limits

- Synthetic reports only. No real Codex replay output was consumed.
- `PASS` means the supplied report satisfies the configured evidence thresholds.
  It does not prove that the underlying decision was correct in a live game.
- The tool is not a replay engine, policy trainer, live observer or input owner.
- It does not import or modify `eval_reader_precision_recall.py`,
  `decision_record.rs`, `run_slo.py`, or the Codex/Gemini worktrees.

## Integration request

Request coordinator integration of branch `maelstrom/replay-scorecard` after its
own lane is ready. The coordinator owns final claim/board updates in the shared
checkout.

No process, controller, capture job, desktop control or client session remains
active.
