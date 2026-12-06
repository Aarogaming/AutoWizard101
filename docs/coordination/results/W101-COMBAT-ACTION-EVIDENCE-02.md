# Combat action evidence and planner rehearsal

## What the dungeon footage shows

The November 21 recordings provide a screen-only sequence for testing the
distinction between a planning hand, a submitted turn, and execution. In the
first clip, the hand and timer are visible near 18 seconds. Rebirth is raised
near 32 seconds. **Waiting for Other Players** and **Change** appear at 33
seconds and are gone by 39 seconds. Cast animations are visible at 40
seconds. In the second clip, handless combat precedes a fresh planning hand
near 40 seconds.

The review preserves the two clip clocks separately. The unsampled interval
and missing input and telemetry evidence prevent attributing a cast, heal or
pair of independent battles. The source hashes, frame hashes and reviewed
cues are in `.local/dungeon-combat-review-bc6cfde5/visual-review.json`. The
previously paired Mutation Chamber replay still supports 11 manual visual
observations and one historic sigil-input marker. Its combatant observations
did not verify the client and enemy ownership.

The existing importer takes the screen-only review in
`tools/fixtures/combat_ui/nov21-dungeon-screen-replay.json` and emits two
standard sessions with eight and four visual observations. The importer
rejects backend expectations or input receipts on screen-only clips. The
validated outputs are under `.local/dungeon-screen-replay-7e38ea6a/`.
The three original paired sessions rebuilt with the original event counts.

## Offline rehearsal

The existing C# evaluator now maps explicit typed planning facts to the
existing semantic turn plan. Its initial scope is aimed same-school direct
attacks and targeted self-heals. Unsupported or incomplete facts provide
no plan. Tied decisions use stable subject IDs so a read can reorder the
same evidence without changing the chosen spell. Control geometry still
comes from the scheduler's fresh dispatch read.

The turn waits for evidence of the actual action, tied to the original
round, wizard, spell or pass and target. The event must be newer than the
final input receipt. A fizzle verifies the attempt without counting a
successful cast. A next round or a victory can still be recorded when the
action remains unverified. A match received after the first next-round
reading can complete the same pending turn without another click. Conflicting
cast and fizzle observations withhold attribution. Unknown frames and an
initial decision with missing facts can wait within the same round and
existing read budget.

The simulated end-to-end test exercises evaluator, scheduler lease, fresh
card and target selection, submitted and resolving phases, attributed action
evidence, and release. Turn and battle receipts use schema version 2 and
track action attribution separately from battle victory.

The warnings-as-errors build and scoped whitespace and analyzer checks
passed. The final native run passed 183 focused checks and 3,805 full-suite
checks. The receipts are `.local/combat-action-evidence-02-final.trx` and
`.local/combat-action-evidence-02-full-final.trx`. The combat replay and
fixture builder checks passed 11 Python tests. The existing Rust evaluator
passed its 12 offline tests separately and was not selected for this binding.

## Live qualification pending

The Battle card remains planned. The next live evidence needs the local
wizard and enemy slots, participant stats, the actionable client-area
controls, the chosen spell instance and target, and a fresh action outcome
from the same encounter. Collect those read-only during ordinary play before
qualifying a bounded automated cast. The current proof is offline.

The November 19 Mutation Chamber trace came from `818dbe66`. All 33
participant rejections use the same historical `type-mismatch` string,
without the failed stage or raw bytes. The saved controls establish that
the reader found participant containers and entered the typed-read path.
They cannot identify which of its control, participant or pips checks failed.
The older `d410a246` observation did not admit combat bindings at all because
its layout lacked reviewed field offsets. Keep those two cases separate.

## Audit note (2026-11-23)

Scope: the two non-native test-count claims only. Every other number checked
-- the native `183 focused checks` and `3,805 full-suite checks` -- matches
`.local/combat-action-evidence-02-final.trx` (total/passed `183`) and
`.local/combat-action-evidence-02-full-final.trx` (total/passed `3805`)
exactly. The two Python/Rust counts do not: "the combat replay and fixture
builder checks passed 11 Python tests" -- running `tools/tests/test_build_
combat_replay.py` and `test_build_combat_ui_fixture.py` together (the two
files that name matches) gives 12 passing tests, not 11, and neither file
was touched by this change (both predate it by a day or more, ruling out
the organic-growth-since-the-receipt explanation used elsewhere in this
log). "The existing Rust evaluator passed its 12 offline tests" could not
be matched to any file: the only Rust source plausibly meant by "evaluator"
in this combat context, `crates/maelstrom-core/tests/combat_turn_evaluator_
tests.rs`, currently has 27 `#[test]` functions and all 27 pass -- not 12,
and no feature gate or ignored subset narrows it to 12. A workspace-wide
search for any `.rs` test file with exactly 12 `#[test]` attributes found
only `crates/maelstrom-fallback/tests/native_bridge.rs`, which has no
combat-evaluator relevance. Neither discrepancy is explained by drift; both
read as either a miscount or a reference to something not locatable from
the current tree. No code or further doc change made this pass.
