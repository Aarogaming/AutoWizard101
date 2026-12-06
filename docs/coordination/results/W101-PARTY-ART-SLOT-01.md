# Recovering one missing card in a recorded party hand

Raid frames 32 and 190 each contained seven spells, but the planning-hand reader located only six outlines. The missing third slot from the right contained Fire Dragon, instance 5309895. The independent artwork search recognized the illustration in both frames. The recorded control identified that instance and marked it unavailable.

The native `--review-w101-coach-hand` fallback runs when a verified selection prompt and aligned resting row leave one interior slot between two measured cards. It uses the neighbors to limit a search for four actual edges in the original image. The complete row must pass the ordinary geometry and backend checks. MaelstromVision searches the measured rectangle with its existing competing spell templates. Only one matching illustration with the backend spell name qualifies. The recovered binding includes its artwork similarity. Its enabled flag still comes from the control and recorded spell eligibility.

## What the coach did

| Recorded evidence | Scheduled Combat Review |
| --- | --- |
| Raid frame 32 | All seven cards bound. Fire Dragon scored 0.932 template similarity and stayed disabled. With either confirmed health reading, the Rust coach proposed the Fire wand spell, instance 5309818, on enemy 2441513947993977929. |
| Raid frame 190 | All seven cards bound. Fire Dragon scored 0.935 and stayed disabled. The yellow-text health reading produced the same wand and target. The unreadable color-only globe still produced a wait. |
| Later raid frames 550 and 610 | The five-card hand still produced Satyr on the injured ally with a confirmed health reading. |
| Four separate Night Orb frames | All previous results were preserved. Wild Blade on Luke was confirmed on frame 1589. The other three waited for hand or prompt evidence. |

The two recovered frames show the same hand. Across all 24 permutations of their four combatants per frame, the spell instance and enemy ID remained stable in 48 scheduled reviews. These are advisory predictions. The recording slice establishes neither a subsequent wand cast nor damage to the proposed enemy.

Five negative controls were run for each recovered frame. Replacing the Fire Dragon illustration with Reshuffle, removing the illustration, and changing the backend spell name each left six bound cards. A wrong wizard and a one-second stale frame clock withheld the hand. All ten cases withheld advice. The edited images had their own health OCR and image hashes. The original captures remain intact.

## Verification

The 12 unmodified frame/globe combinations and ten negative cases ran through the ordinary read-only `--replay-party-hand` card. Each request completed with game writes and dispatch disabled. Local inputs, report paths and case outcomes are indexed in `.local/party-art-replay-20261128/comparison.json`. Run `python .local/party-art-replay-20261128/compare.py` against the local archive to reproduce them. The additional roster comparisons are in `orders.json`.

The Release warnings-as-errors build passed. The five focused native test classes passed all 73 tests, including synthetic geometry at two scales and artwork/eligibility independence. The receipt is `.local/party-art-replay-20261128/verified.trx`. The repository regression tests need only the packaged spell artwork.

The fallback runs during saved-hand review. It leaves end slots, hovering rows and multiple gaps for other recognizers. Full client-scale coverage and live party operation remain unqualified.
