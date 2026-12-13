# Fairgrounds round and refill evidence

The named Fairgrounds player already ran entry, play, the return to the Play page, and final Idle under one scheduler owner. Its previous completion check used the number of boards entered. Cleanup could therefore hide a failed final round. The player also wrote the same filenames on every round of a batch.

## What the visit now records

The existing `fairgrounds-visit --play-fairgrounds-game potion-motion --rounds N` path writes version 2 of `fairgrounds-routine.json`. The receipt contains the operation ID, scheduler trace ID and target. Each round links to its own evidence directory. A single round keeps the historical filenames in the visit directory. A batch uses `round-01`, `round-02`, and so on. All rounds share the original input lease.

| Field | Evidence |
| --- | --- |
| `played` | Boards entered. Kept for readers of the older report. |
| `roundsVerified` | Rounds for which the configured game player confirmed its outcome. Full Potion Motion requires captured frames, a verified slide and natural Rewards or Scores. Sorcery's bounded swap trial verifies its own objective. |
| `returnedFromRounds` | Successful after-round graphs. A rejected return remains a failure even if final cleanup succeeds. |
| `idleVerified`, `finished` | Native Idle verification and completion of the final graph. The close-only operation still requests zero rounds. |
| `potionStock.usableDelta` | Difference between two exact, comparable counts. Zero is a measured result. Null means the visit cannot establish a change. |

Potion Motion attempts the baseline when it recognizes the sigil, then takes a fresh scene observation before sending input. It reads stock again after verified final Idle. An entry from an active board can still report its ending balance. The existing stock reader checks current client resources and falls back to its calibrated Tiny HUD layout. It requires two fresh agreeing HUD frames. Unknown layouts, mixed sources, and incompatible characters cannot establish a gain. Anonymous readings also require continuity through the visit. No stock probe runs between games.

An unverified player outcome prevents the next Play. The existing finish graph can still restore Idle while the owner retains control. A capture-only visit can complete its capture and records zero verified plays.

## Offline evidence

The test feeds the recorded frame, slide, drag and ending values below through the production Potion Motion verifier and the scheduled host with simulated menu transitions. The first two source visits also have saved reports from the original graph host. The source is `.local/luke-potions-242aef8be219495e98a5ed3cfecbac47/data/operations/<operation>/potion-motion-drag.json`.

| Source operation | Frames | Verified slides / drags | Observed ending | New host result with successful cleanup |
| --- | ---: | ---: | --- | --- |
| `44d33578dc1c4382a33fd11d65f4f603` | 2,239 | 142 / 142 | Rewards | Completed |
| `aca1abcd78114fea805716dc984d34fe` | 3,199 | 217 / 217 | Rewards | Completed |
| `d7b8f334e91841e3a784c7d574b86902` | 2,010 | 129 / 129 | Rewards | Completed |
| `f178c883017a44d9a212ef2783c02c48` | 335 | 20 / 21 | Window recovery unverified | Failed, Idle verified separately |

The batch tests cover two results under one lease, a failed second round, and a rejected return after a successful game. Other cases exercise a missing verifier, empty capture evidence, mid-board entry, anonymous stock across a guided resume, and comparable versus unknown stock. The two-bottle gain in the batch test is simulated. Historical live stock observations are separate evidence.

The filtered Release run passed 207 tests with warnings treated as errors. The result is `.local/fairgrounds-session-proof/rounds.trx`. The test filter was `FullyQualifiedName~W101Fairgrounds|FullyQualifiedName~W101ConjurationRefill|FullyQualifiedName~W101PotionMotion`. In the shared checkout the existing local build override excluded two untracked test files for Diego and quest travel whose supporting types were unavailable.

Live qualification still needs a supervised named batch on the installed build, starting at the sigil, with an independent before/after belt count and final Idle check. Travel to the sigil and unattended repeatability are open. This change adds no travel or gameplay controller.
