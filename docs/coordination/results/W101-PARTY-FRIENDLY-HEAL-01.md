# Which wizard benefits from Satyr?

The party hand reviewer now forecasts a single friendly heal for each allied wizard whose current health, maximum health and identity it can establish. In the saved raid, Luke could heal his teammate for the full 860 base HP. Casting the same card on Luke would restore zero. The recording contains the planning hand. It does not establish that anyone cast Satyr.

| Saved hand | Luke | Teammate | Existing coach choice |
| --- | --- | --- | --- |
| Night Orb, round 1, frame 1589 | 5,073 / 5,073, gain 0 | 6,869 / 6,869, gain 0 | Wild Blade on Luke |
| Raid, round 2, frames 550 and 610 | 5,034 / 5,034, gain 0 | 3,749 / 4,887, gain 860 to reach 4,609 | Wait on both frames |

## How the estimate works

The existing `--review-party-hand` command checks the hand, selection prompt, duel, round and local health globe. The new estimate matches each participant's owner ID and control index to the visible combatant control in the same observation. These two roster readings share a source. A contradictory owner, duplicate control or invisible control withholds advice. With a missing identity, the review can continue and the affected recipient has a null projection. Roster order has no bearing on the result.

A castable card with one immediate, positive healing effect matching the card's school and target code 9 produces `candidates[].friendlyHealOptions`. Each recipient's projected gain is the smaller of base healing and missing HP. Unknown maxima and downed wizards have separate statuses. Enemy recipients, self-only cards, group heals and disabled cards produce no ally estimate. The target-code vocabulary comes from the vendored `EffectTarget` enum in `third_party/wizwalker/wizwalker-master/wizwalker/memory/memory_objects/enums.py`.

The estimate excludes modifiers, criticals, fizzles, revival and intervening damage. The coach still scores self-healing. Ranking a teammate alongside an attack, charm or pass and verifying whom a cast actually healed remain open.

## Reproduce offline

Run `maelstrom-combat-log --review-party-hand <read.json> <binding.json> <globe.json>` with the following triplets in the main checkout's `.local/party-owner-coach-replay` archive.

- Night Orb uses `orb-r1-1589-read.json`, `orb-r1-1589-bind.json` and `orb-r1-1589-globe.json`.
- Raid uses `raid-3-read.json`, `raid-3-binding.json` and `raid-3-yellow.json` for frame 550. Use the corresponding `raid-4` files for frame 610. Both frames depict the same hand.

All 36 before/after comparisons passed. Three use the original observations. The other 33 vary roster order, ally or enemy health, maximum HP, owner identity, visual agreement, eligibility or target mode. Every case returned `dispatchAuthorized: false`. The three recorded coach choices stayed the same. Source hashes, executable hashes and individual results are in `.local/party-friendly-heal-20261128/{before,after}.json` in the replay worktree.

Run `cargo test --locked --offline --release -j 1 -p maelstrom-w101 --test combat_turn_evaluator_tests -p maelstrom-fallback --bin maelstrom-combat-log` for the 50 evaluator tests and 15 adapter tests. All passed. Package Clippy finished with one existing warning in `routine_replay.rs` about constant-size chunks. This work used saved files only.
