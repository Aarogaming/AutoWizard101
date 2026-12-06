# Why eight Twoface turns went unplayed

Eight historical Battle attempts ended with `combat-round-changed-before-planning`. Across two duels, the receipts recorded 130 calls to the planner, zero saved plans and zero input attempts in those turns. On the first planning round in each receipt, Luke's hand remained observable for 17.8 to 29.0 seconds between the first and last planning sample. The median gap between those samples was 1.67 seconds across 122 intervals. This localizes the recorded failure to reaching a decision before dispatch. The receipts lack timings and refusal reasons for individual planner calls.

## Replay through the Battle card

All 130 opening-round samples were replayed through the existing offline scheduler and its bundled Rust coach. Each row was joined to the native snapshot by the tree's **state observation** timestamp, process, duel, round and sole player. The Battle replay reports the **tree completion** timestamp. Both timestamps and the JSONL line number were checked on the same original tree. Each proposed card matched an enabled control by instance ID. Each proposed target matched Luke or a living opponent on the other team.

| Historical visit | Round | Planning samples | Proposed play on replay |
| --- | ---: | ---: | --- |
| 164611 | 6, 8, 10, 12, 14 | 12, 17, 17, 16, 18 | Fireblade on Luke in all 80 samples, instance 6083483 |
| 183808 | 3 | 16 | Fire wand hit on the observed enemy, instance 4207589 |
| 184539 | 7 | 18 | Wait on every sample |
| 185712 | 25 | 16 | Wild Blade on Luke, instance 4207556 |

The coach produced 112 advisory choices across seven turns. Round 7 had five enabled, decoded instances across three spells: two Primordials, Reshuffle and two Empowerments. The bundled Rust forecast marked all five as having unmodeled effects. Two other slots had type mismatches and their identities remain unknown. This is a concrete hand for testing utility-spell evaluation and discard/redraw decisions. In the five Fireblade rounds, the same instance remained in the recorded hand. Counting its repeated recommendation as five successful casts would give an incorrect impression of blade use.

The separately built development Rust reviewer returned the same instance and target, or the same wait, on the first sample of each of the eight turns. No live dispatch occurred. These recordings predate the current client build. Winning a battle, deciding when a repeated blade adds value, and the effect of each play on subsequent hands require additional evidence.

## Night Orb party check

The development reviewer bound Wild Blade 4880430 to Luke on Night Orb frame 1589. Substituting the health globe from frame 1236 yielded a wait. Both checks completed with dispatch disabled. The copy of the Rust reviewer bundled in the rehearsal folder rejected the party-review command with exit code 1. Using the development binary verified the party code path independently. The installed host's reviewer version was not checked.

## Reproduction and evidence

For each selected observation, run `ProjectMaelstrom.exe --replay-battle-card <saved-live-combat-read-directory> <new-output-directory>`. Match the resulting decision to the original complete tree row. For the separate party check, run `maelstrom-combat-log --review-party-hand <orb-r1-1589-read.json> <orb-r1-1589-bind.json> <orb-r1-1589-globe.json>`, then repeat with the frame 1236 globe.

The original recordings are under `F:/Modlists/AutoWizard101/.local/twofaces-visit-01` and `.local/party-owner-coach-replay` in that checkout. The worktree's `.local/battle-stall-rehearsal/20261128T075353Z/summary.json` identifies each input, executable hash, first-sample decision and party receipt. Its sibling `all-planning-replays.json` identifies all 130 output paths, hashes, tree times and decisions. All 130 saved-hand scheduler runs exited 0 and reported zero dispatches.
