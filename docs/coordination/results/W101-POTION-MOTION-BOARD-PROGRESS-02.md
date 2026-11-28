# Potion Motion board progress without a score read

The three November 25 refill visits reached Rewards and added one usable
potion apiece. Each run stopped issuing drags while waiting for confirmation
of its last released move. The saved delayed crops display 3,120 at level 5,
4,330 at level 6, and 1,355 at level 2. The old reader returned no score for
the first and third crops and recorded 30 for the middle crop. It skipped
reading the board whenever the score was absent or failed to increase.

Full Potion Motion now reads the grid independently of the score. After a
released drag, two fresh settled reads must agree on the same changed grid
with no match still clearing. The next move then uses a freshly verified
settled board. The calibrated palette still bounds recognition. When the
level text is unreadable, the last confirmed palette can interpret the board
while the observation retains a missing level. Reports distinguish board
progress from a verified score increase. The one-drag diagnostic retains
its existing score-based check.

The source observations were one delayed frame per run. The saved-frame
checks cover changed grids and a candidate next move. A separate test covers
the two-frame gate, including stale, changing and unreadable evidence. A
live repeat is still needed to measure the result after the previously
unverified drag. No live input was sent during this checkpoint.

All three saved grids decoded and produced a legal next move. The full native
suite passed 4,875 tests with the saved-board replay enabled. Scoped whitespace
and analyzer checks and the project board check passed. The receipt is
`.local/four-minigames-20261125-023524/potion-motion-board-progress/potion-motion-board-progress-full.trx`.

If a released drag leaves the grid unchanged, full play can replan after a
15-second grace period. Recovery requires two fresh observations of the same
settled grid after the grace period without evidence of a score advance or
level change. The scheduler restarts the grace period after a focus resume.
The planner excludes the unconfirmed swipe on that grid and may choose a
different legal move. It clears the exclusions when the settled grid changes.
If no untried move is available, it continues monitoring for a new board or
the game's result screen. The regression covers early, stale, changed-level,
and unreadable frames plus the planner's alternative selection. This is an
offline recovery check, pending live qualification.

The unchanged-grid candidate passed all 4,877 native tests with the three
saved-board replays enabled. Scoped whitespace, analyzer and project-board
checks passed. The receipt is
`.local/four-minigames-20261125-023524/potion-motion-board-progress/potion-motion-unchanged-recovery-full.trx`.

## Refill swipe selection

Full Potion Motion play first tries the usual highest-scoring swipe. It keeps
that swipe if the surviving bottles offer a further scoring move after gravity
and any visible cascades. New bottles enter the model as unknown. When the
best swipe leaves no visible continuation, the planner considers other scoring
swipes. Among equally valuable alternatives it prefers two different lines
that can still score. If all choices depend on new bottles, it takes the
immediate match. The one-drag diagnostic keeps its original scoring rule.

The November 28 replay compared 16 boards from two recorded games, including
13 grids read from saved images, two final pre-swipe grids and the settled
level-13 end board. One decision changed. At 9,070 points the old planner
shifted column two up one and the resulting 9,130-point board had no scoring
move. The refill planner shifts row two right two. With replacement bottles
unknown, that leaves seven possible scoring shifts across two rows before any
refill-dependent cascades. The other game's 4,110-point baseline kept its
original swipe. Its separate input-readiness failure remains open.

Replaying the changed decision took a median of 7 ms over seven warmed calls
on this machine. Timing covers the planner alone. The 104 focused native
tests passed with the existing test-build exclusion for two unrelated Diego
and quest-travel test files. Receipts are in
`.local/potion-refill-continuation-20261128/saved-board-replay.json` and
`refill-planner.trx` in the same directory. Refill speed and actual rewards
under the new strategy still need a future live comparison.
