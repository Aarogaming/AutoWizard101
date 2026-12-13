# Pip costs and self-healing in party replay

The saved raid hand contains a castable Satyr for 860 base healing. Luke has 5,034 maximum HP. The reader can see whether the control is available, while the numeric pip cost is unknown. The Rust adapter previously supplied zero to the evaluator. On two frames, changing Luke's HP to 5,014 made the coach recommend spending the turn to restore 20 HP.

Observed cards now carry their missing cost into the evaluator. An unpriced heal receives the existing overheal penalty at high health. The evaluator still considers the spell when its control confirms eligibility. A verified zero-pip heal retains its original score. A numeric pip pool alone cannot establish the affordability of an unpriced card.

## Before and after

| Evidence | Previous advice | Updated advice |
| --- | --- | --- |
| Raid frames 550 and 610, original 5,034 HP | Wait | Wait |
| Same frames, 20 or 100 HP missing | Satyr on Luke | Wait |
| Same frames, 500 HP missing | Satyr on Luke | Satyr on Luke |
| Same frames, 1,006 HP remaining | Satyr on Luke | Satyr on Luke |
| Night Orb frame 1589, original 5,073 HP | Wild Blade on Luke | Wild Blade on Luke |
| Same Night Orb frame, 1,014 HP remaining | Satyr on Luke | Satyr on Luke |

There were 48 comparisons across two encounters. Three used the recorded inputs unchanged. The other 45 used synthetic edits to the saved readings. Two raid frames cover the same planning hand. Four recommendations changed. A stale globe, two players with matching HP, or eligibility that disagreed with the visual hand still withheld advice. Every recommendation remained advisory. The HP variations changed the evidence after OCR and do not qualify image recognition, casting, ally healing or battle completion.

## Reproduction

The Rust reviewer's existing `--review-party-hand` command accepts the hand, visual binding and health-globe receipts. Source triplets under `.local/party-owner-coach-replay` in the recording archive:

- `raid-{3,4}-read.json`, each with its matching `-binding.json` and `-yellow.json`.
- `orb-r1-1589-read.json`, with `orb-r1-1589-bind.json` and `orb-r1-1589-globe.json`.

For a low-health comparison, change the bound player's `Health` and the corresponding globe match text together, preserving HP maximum, spell instances, eligibility and party roster. The separate stale-globe case changes only backend HP. Per-case inputs, source hashes and results can be reproduced with the local rehearsal script under `.local/party-healing-rehearsal-20261128`. Its `baseline.json` and `after.json` contain both executable hashes, the changed HP and target IDs.

Run `cargo test --locked --offline --release -j 1 -p maelstrom-w101 --test combat_turn_evaluator_tests -p maelstrom-fallback --bin maelstrom-combat-log` for the evaluator and adapter regressions.

Clippy on the W101 crate stopped at two existing self-subtractions in `castle_housing_and_plot_engine.rs`, lines 430–431. The focused test command passed all 62 tests.
