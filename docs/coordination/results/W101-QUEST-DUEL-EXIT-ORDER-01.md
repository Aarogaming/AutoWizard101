# Handing control from Battle back to the quest

Questing, dungeon progression and navigation now read the same combat state from MaelstromDataHub. A verified planning hand keeps Battle active while the hand is hidden during an animation. A verified exit clears the combat tags while preserving the dungeon tag. A delayed hand cannot reopen the encounter. A newer planning hand can open the next one.

Battle and Turn publish the game client binding and the acquisition time of the observed victory. At equal timestamps an explicit exit wins over a hand or a tag. A wizard or client change invalidates the previous observation. The quest still requires fresh journal evidence before proceeding past its battle objective.

## Offline evidence

Replayed the [four recorded fights](W101-RECORDED-EXIT-HUD-01.md) through the native data hub, navigation projection and Rust progression evaluator. The replay checked the hashes of 105 saved frames, used the recorder's observed start and exit boundaries, and tried both supported combat tag spellings. Each replay also delivered an old hand, an equal-time tag, a fresh journal and a new hand. These follow-ups were staged. The Detolli objective came from a separate saved journal and remained constant for this comparison.

| Check | Previous build, f48be06c | Updated build |
| --- | ---: | ---: |
| Decisions where the combat context, navigation or Rust proposal disagreed with the expected phase | 106 of 242 | 0 of 242 |
| Disagreements while combat was active | 74 | 0 |
| Disagreements outside combat | 32 | 0 |

The scheduler regression uses an inert target and simulated child receipts. It verifies one Battle step, two waits through delayed or unchanged evidence, then one navigation step after the journal changes to Talk To Penny. Separate regressions cover a client change, hidden panels, equal timestamps and the next hand. Three regression cases failed against the earlier build.

The Mount Olympus dungeon rehearsal exposed a second fault. A nested Battle could finish without publishing its victory to the quest router's hub. The dispatcher now passes that hub to Battle. The complete rehearsal again reaches victory, restores the quest deck and records the boss observation. The expanded Release run passed all 199 checks.

The scheduled party hand review also reproduced its original reports. In the raid the coach chose wand instance 5309818 for enemy 2441513947993977929. In Night Orb it chose Wild Blade instance 4880430 for self 1688849862594384.

## Reproduction and limits

- Run `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --filter FullyQualifiedName~W101CombatExitOrderingTests` for the portable regression. The recorded comparison used `pwsh -NoProfile -File .local/quest-exit-order-20261128/replay.ps1 -Name before` on the previous build and `-Name after` on the updated build. Detailed rows and the focused test receipt are in `.local/quest-exit-order-20261128/`.
- Run `python .local/quest-owner-20261128/review_party.py` for both archived party hands. It checks input hashes and compares the complete coach reports.
- The recording tests supplied the exits from saved evidence. They establish ordering and handoff behavior offline. Detecting a fresh live exit, completing a fight, and earning quest credit still need independent observations in a live session.
