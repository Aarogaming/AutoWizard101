# Twoface hand recovery and post-battle quest credit

The Battle card's offline reviewer and the native Battle reader now use the same rule for a partially decoded solo hand. If the coach has no supported cast, the rule can identify one spare copy of an ordinary utility card. It requires two distinct, usable instances with matching template and effects, a verified owner and planning turn, a living opponent, and the wizard above 45% health. The live reader also requires both instances to be placed on screen. A missing slot gives no evidence about what a heal or enchant could target.

The recorder's `proposal` field continues to describe casts. A separate `handManagement` field records the proposed discard and its instance. The named encounter runner retains its existing limit of one discard attempt per round and its hand-change check. The replay sends zero inputs.

## Twoface and Night Orb

| Saved observation | Result |
| --- | --- |
| Seven Twoface turns, 112 planning observations | All 112 original cast recommendations retained their spell instance and target. |
| One stalled Twoface turn, 18 planning observations | All 18 selected Primordial 4207537 as the spare copy, preserving Primordial 4207540. The two undecoded slots remain unknown. |
| Night Orb, player hand and health globe from frame 1589 | The bundled Rust reviewer returned Wild Blade 4880430 targeting Luke. |
| The same Night Orb hand with the globe from frame 1236 | The reviewer withheld the recommendation because the images differed. |

The 130 observations span eight distinct turns in two historical duels. The source logs contain no resulting discard, draw, cast or victory attributable to this replay. Qualifying the discard on a current client requires seeing the intended instance leave the hand, its sibling stay, and a subsequent playable hand or verified round transition.

## Quest handoff

After Battle reports completion, the progression conductor keeps the timestamp of the last accepted journal objective. A delayed defeat count cannot supersede the later Talk To objective. Conflicting readings at the same time wait for another observation. Repeating the same reading is safe, and a newer, distinct defeat objective can authorize the next encounter. Once the next objective is tracked, a missing journal field cannot finish it. A fresh empty journal can still close an uncounted boss visit. The regression uses scripted journal evidence.

## Reproduce

- Run the normal Battle card with `ProjectMaelstrom.exe --replay-battle-card <saved-read-directory> <new-output-directory>`. Match the report's turn and observation timestamp to the original tree row. The input index is recorded in [the previous stall rehearsal](W101-BATTLE-STALL-REHEARSAL-01.md).
- Run the bundled Rust reviewer's `--review-party-hand` with the Night Orb hand, binding and health globe for frame 1589, then substitute the frame 1236 globe.
- Run `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --filter FullyQualifiedName~W101BattleCycleJournalTests`. The [saved utility hand](../../../ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/Combat/twoface-utility-hand.json) includes its source log digest and tree timestamp.
- Local receipts for this worktree are under `.local/cycle-journal/20261128T080845Z/receipt.json` (source and result digests for every window) and `.local/cycle-journal/checks/final.trx` (focused combat and quest suite).
