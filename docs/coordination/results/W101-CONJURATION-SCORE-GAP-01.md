# Conjuration board progress with unreadable score

On November 25 the full Conjuration visit reached level 35 at the Bastion sigil.
The owner helped flip cards when play stalled, so this is an assisted run. The
game reached Rewards, its panels closed, and the shared scheduler verified
native Idle. The HUD went from four empty bottles to one usable potion.

The level-35 trace recorded score 111,099 immediately after the third flip of
slots 0, 23, and 35. The next reads at 505.5 and 755.5 ms after that score sample
showed all three selected slots cleared and 39 remaining backs. Both footer
reads contained `Level: 35` without a score. The former parser discarded the
level along with the unreadable score. The planner never entered its probing
loop at level 35 and waited for the natural result when it could no longer
verify the match. That is a board verification gap. The trace does not
establish why OCR missed the score or explain all owner interventions.

The source change reads the level on its own. The full game can confirm a
released group's result using two fresh same-level reads with the selected
slots cleared and the remaining slots still face down. Probe and preview
recovery can continue on verified board evidence. A next level with no score
requires a second frame of the next round. Unknown scores remain unknown in
observations. Quick Refill retains its explicitly configured score threshold.

The staged change passed 184 focused native tests and the final candidate
passed all 4,871 native tests, scoped whitespace and analyzer checks. The
newer build still needs a live Conjuration holdout. Evidence is under
`.local/four-minigames-20261125-023524/`, with the source trace in
`data/operations/d28e0cbc572448d8ae650982896d70f2/conjuration-match.json` and
the test runs in `conjuration-board-progress.trx` and
`conjuration-board-progress-final.trx`.

Potion Motion uses the same shared Real frame reader, but its own play loop
still requires a readable score before attempting to decode the post-drag
grid. In the second live visit the 15th drag was released, 14 earlier slides
were verified, and the game reached its own Rewards while Maelstrom was
waiting to verify the last drag. The last verified slide ended at 3,106 on
level five. The HUD afterward showed two usable potions. The independent
Potion Motion follow-up is to recognize the board even if the footer score is
unavailable, require a settled changed grid after release, and replay this
visit before enabling that fallback live.

All four visits reached Rewards and independently verified native Idle. The
HUD changed from 0/4 to 4/4, one usable bottle per visit. The elapsed times
below run from countdown placement to the recorded Rewards continuation and
the completed Idle receipt. The assisted Conjuration visit includes a focus
wait during cleanup. Each Potion Motion visit ran in natural finish mode.

| Visit | Game | Rewards | Idle | Usable potions |
| --- | --- | ---: | ---: | ---: |
| 1 | Conjuration, assisted | 23:47 | 29:23 | 1/4 |
| 2 | Potion Motion | 1:34 | 2:08 | 2/4 |
| 3 | Potion Motion | 1:52 | 2:10 | 3/4 |
| 4 | Potion Motion | 1:14 | 1:32 | 4/4 |

The shortest Potion Motion had five verified slides in six attempts. The
planner waited on the last attempt and recognized a natural Rewards screen.
An older targeted Conjuration entry into level three verified one bottle and
reached Idle in 1:26 in `.local/conjuration-rust-20261120-205210/`. The
natural finishes and the targeted cutoff are separate comparisons.
