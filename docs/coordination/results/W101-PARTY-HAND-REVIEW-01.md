# Reviewing a party planning hand offline

The existing Rust combat log now accepts a saved multiplayer hand with independent evidence for the local wizard. It can evaluate the local wizard's self spells and attacks against opposing creatures. A party review yields `party-replay-advisory` or a wait. The native Battle input path accepts neither as permission to cast.

## Reproduce a review

1. Take one complete recorded planning observation. Use the normal prediction input with its target and cleanup result from the **same recording operation**, the tree's observation ticks, and its combat context.
2. Use Maelstrom's `--review-w101-coach-hand` on the original tree and paired PNG, specifying a candidate wizard owner ID and the frame UTC ticks from the recording. The resulting visual receipt supplies card instance IDs, observed eligibility, the selection prompt and source time.
3. Run `--find-in-frame` on that same PNG. Search for the candidate's current HP in the bottom-left health globe. For the reviewed HUD, the normalized search rectangle is `{"x":0,"y":0.852,"w":0.055,"h":0.095}`. Both color and yellow-text contrast are available. A single exact match must lie inside that rectangle even if the search expanded.
4. Pass the three reports to the coach.

```text
maelstrom-combat-log --review-party-hand planning-read.json hand-binding.json health-search.json
```

The reviewer requires agreement on the image hash, image size, source time, duel, round, visible card instances and current eligibility. Each player's health must be visible and exactly one player must match the globe. Another player's matching HP, stale observations, a partial hand, or a hostile player withholds the review. Reordering a roster cannot change the actor or break an enemy-target tie. The ordinary prediction entry point still requires its original single-player evidence.

## Recorded results

| Saved encounter | Observations | Outcome |
| --- | --- | --- |
| Night Orb, round 1 | Frames 534, 884, 1236 and 1589 | OCR read 5,073 HP in all four. Two frames lacked a confirmed selection prompt and one lacked a bound visual hand. Frame 1589 confirmed all four cards and selected Wild Blade instance 4880430 on Luke across all 24 roster orders. |
| Night Orb, round 2 | Frames 3325, 3365 and 3403 | All three matched Luke at 4,654 HP and seven spell instances. The coach chose Wild Blade instance 4880282 on Luke in all 24 roster orders per frame. These 72 checks cover one hand. |
| Separate raid, round 2 | Frames 32 and 190 | The backend had seven cards. Only six could be placed on screen, so the review withheld advice. |
| Same raid, round 2 | Frames 550 and 610 | Yellow-text OCR found Luke's 5,034 HP. All five cards matched. The advisor returned a wait. Fire Dragon and Reshuffle were grayed, and the remaining cards produced no supported play for Luke at full health. |

The original color OCR found the raid globe in one of four frames. Yellow-text found it in all four. The round-2 Night Orb pairs also withheld when given an adjacent frame's globe receipt. Local evidence lives in `.local/party-owner-coach-replay`, including `nightorb-round1.json`, `replay-summary.json`, `raid-holdout.json`, `raid-contrast-replay.json`, and the native image-search and binding receipts. Four Rust regression tests cover reordered rosters, conflicting card or player evidence, stale or misplaced image readings, and explicit wait reasons for incomplete native observations.

Selecting another party member for healing, predicting allies' actions, alternative HUD layouts, and a full party victory remain unqualified. The replay ran entirely offline.
