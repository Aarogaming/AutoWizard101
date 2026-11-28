# Quest recovery at low health and partial potion stock

The resource service, quest planner and navigation card now use the same interpretation of health and mana. A current/maximum pair takes precedence, followed by an explicitly normalized ratio, then a percentage. Thus `health.percent = 1` means 1% health and `health_ratio = 1` means full health. A reported potion charge of 0.75 supplies zero usable bottles, including on later observations that omit stock.

## Offline replay

The recorded journal named Detolli the Destroyer in Forlorn Tayg. Two separate party recordings identified Luke at 5,034/5,034 and 5,073/5,073 HP. We paired those readings and twelve constructed cases with the journal, four potion charges (0, 0.75, 1.99, 2) and four phases (overworld, a second overworld observation without stock, active duel, and overworld after exit). Low health, partial stock and duel transitions in this exercise are staged. The saved health readings belong to their original encounters.

All 224 combinations agreed with independently computed health, mana, stock, navigation readiness, quest target and Rust planner action. Before the change, 136 combinations disagreed on at least one field. The repair changed 40 proposed actions.

| Previous action | Corrected action | Cases |
| --- | --- | ---: |
| Engage the quest enemies | Divert to refill | 18 |
| Engage the quest enemies | Use an available potion | 18 |
| Use a potion | Divert to refill | 4 |

All 56 active-duel cases selected the Battle card. The existing quest rules request recovery below 30% health or 12% mana. The navigation card has its own stricter readiness threshold of 35% health and 15% mana. The replay exercised the quest thresholds on both sides. It established what the scheduler can request under those observations. Actual recovery, travel and combat outcomes still need separate live verification.

## Reproducing the evidence

The tracked regression suite is `ProjectMaelstrom/ProjectMaelstrom.Tests/W101ProgressionVitalsTests.cs`. It exercises the shared resource projection, the Rust-backed progression router, the navigation request and an offline scheduler handoff from a planning hand to recovery.

Run `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --filter FullyQualifiedName~W101ProgressionVitalsTests` with the workspace's Rust bridge available. On the evidence machine, the archive-backed comparison is in `.local/quest-vitals-20261128/`. Run `pwsh -NoProfile -File .local/quest-vitals-20261128/replay.ps1 -Name after`, then `python .local/quest-vitals-20261128/verify.py` to compare the fixed build with the saved baseline. The journal comes from line 8 of operation `5ea977c833294b06806d261f0d07b11a`. The health readings come from `party-owner-coach-replay/raid-1-read.json` and `orb-r1-1589-read.json`.
