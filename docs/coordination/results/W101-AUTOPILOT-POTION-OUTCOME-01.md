# Verifying a potion through the whole-game scheduler

The quest, dungeon, and whole-game autopilot now call [one potion operation](../../../ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestPotionRecovery.cs). The local integration branch combines the battle worktree at `4287a162` with the committed whole-game composer at `f64b5d28`. The two source branches and the shared checkout were left intact.

The Rust planner may request a drink from its resource summary. Before a click, the scheduler checks its input lease, client, wizard, usable stock, health, and mana against fresh data from the service. A missing baseline can be refreshed within the remaining tick budget. After one released click, the operation waits for a newer sample showing exactly one bottle spent and both vitals full on the same wizard and zone epoch. An uncertain result ends the run with no second click. Unconfirmed release requires input recovery. Each caller retains its configured flask rectangle. The whole-game report links the individual resource evidence for each dispatched and observed recovery.

## Offline checks

- Seven whole-game cases exercised the composer, actual Rust planner, scheduler and simulated input. Six failed before the repair. All seven passed afterward. They cover delayed success, unchanged stock, a different character, a missing baseline, a baseline that arrives on the next tick, a rejected click and an unconfirmed release. The suite also passed 22 existing quest and dungeon potion cases. The combined run passed 80 tests. The local receipts are `.local/autopilot-potion/before.trx` and `scoped.trx`.
- Replayed 16 archived resource observations through the combined build. Seven qualified baselines yielded 56 expected comparisons with staged subsequent readings. None of the archived baselines documents a real drink. [Original evidence and cohort](W101-QUEST-POTION-OUTCOME-01.md)
- The scheduled read-only party Review reproduced the raid wand and Night Orb Wild Blade recommendations and both pinned reports. Reproduction uses `.local/autopilot-potion/review_party.py` and `.local/autopilot-potion/replay.ps1`.

Run `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --filter FullyQualifiedName~W101QuestPotionRecoveryTests` with the current Release Rust library available. A live drink, live target geometry, and deployment remain unqualified.
