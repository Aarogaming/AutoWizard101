# Verifying potion recovery during a quest or dungeon

The quest dispatcher previously reported that the wizard drank a potion as soon as the flask click was accepted and released. The quest and dungeon drink steps now use the same resource evidence as the existing potion verifier. The Rust planner can propose drinking. Its proposal finishes only when Maelstrom observes the effect on the intended wizard.

Before the click, the dispatcher checks the current client, character ID, usable stock, health and mana. The host’s UI observation pump now delivers the identity and resource sample together through MaelstromDataHub. It retains the UI acquisition time and checks the sample against its reception time. This matters when the resource read finishes after the UI scan. The dungeon planner counts whole usable bottles even when the belt includes a fractional charge.

After one released click, the dispatcher waits up to 15 seconds for the same wizard, client and zone-transition epoch. A newer observation must show exactly one whole charge and one usable bottle spent, unchanged capacity and maximum vitals, and full health and mana. The before and after observations are each subject to their own freshness check. The step writes `potion-recovery.json` beside its scheduler receipt. The conductor can refresh a missing baseline before any click. After a released click with an uncertain outcome it records `Unknown` and withholds a second drink. An unconfirmed release enters input recovery.

## Offline evidence

| Input | Result |
| --- | --- |
| 4,461 archived UI results inspected | 16 contained a resource reading. Seven supplied verified character ownership, full health (1,022), full mana (76), and one usable bottle. The other nine did not qualify. |
| Eight staged outcomes on each of the seven qualified baselines | All 56 matched expectations. Seven spent exactly one bottle and restored vitals. The remaining 49 withheld credit for unchanged stock, unchanged or partially restored health, another character, an early reading, a changed capacity, or a combat interruption. |
| Scheduler, dispatcher and host regression tests | 181 passed, including 22 quest potion cases covering delayed evidence, fractional charge, a changed wizard or epoch, and unconfirmed release. The delayed case clicked once. |
| Two saved party hands through the scheduled Review card | The raid still selected `Wand-Fire-T8-Blade-006` against an enemy. Night Orb still selected `Wild Blade` for self. |

The seven qualified recordings show a healthy wizard on an earlier build. None records a verified drink. The 56 altered sequences exercise the comparison logic offline. Live recovery on the current Fire wizard remains unverified.

## Reproduction

- Run `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --filter FullyQualifiedName~W101QuestPotionRecoveryTests` for the portable scheduler tests.
- The local archive replay verifies its input hashes with `pwsh -NoProfile -File .local/quest-potion-outcome-20261128/replay.ps1`. Its input manifest, archive readings, branch results and expanded `final.trx` are in `.local/quest-potion-outcome-20261128/`.
- Run `python .local/quest-owner-20261128/review_party.py` for the two saved party decisions.
