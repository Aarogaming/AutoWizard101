# Battle card coach replay

Select **Battle**, set planner mode to **rust-replay**, and set **Saved encounter or observer folder**. Supply a recording with encounter.json or a single observer window containing ui-result.json and ui-observations.jsonl. The CLI uses the same deck admission, card, scheduler, and bundled Rust hand predictor.

    ProjectMaelstrom --replay-battle-card <saved-folder> <new-output-folder>

Read the job-card receipt and battle-coach-replay.json in the resulting operation folder. Completion means the review processed all windows. The card has no input lease in this mode. Each candidate recommendation must match the observed actor, duel, round, instance and timestamp. Incomplete rounds and ambiguous ownership are counted independently. The live dispatch adapter still requires qualification. A saved suggestion supplies no evidence that a player followed it.

## November 27 offline results

- Fireblade. The enchantment replay matched base instance 1387785 to replacement 1387867, with 45% read back. At 46 s the video shows the +45% indicator over Luke Skywalker; at 47.4 s it has floated upward. The clip ends at 60.15 s during the enemy action. Ten of 60 tree samples contained a hand, all before resolution. The next planning hand and a backend-owned effect instance remain unknown.
- Twoface mentorship. The deck processed 623 trees from 11 windows. All 177 hand samples lacked a bound round. Previously reviewed ending footage shows a human-played result. This replay cannot establish that the coach could play that entire fight.
- Three separately bound Twoface opening hands. The same card returned Wild Blade (4414924), Fireblade (6083483), and Fireblade (4207552), each on the observed caster. These belong to separate duels.
- Night Orb holdout. The card processed 90 trees and found 49 hand samples across rounds 1 and 2. Two friendly participants were marked as players, and the observer receipts contained no wizard reference. The solo advisor withheld its choice in each case.
- School sensitivity. Two synthetic copies of the same two-card hand used one Death charm and one Balance charm. Changing only the wizard school in the combat model changed the chosen charm to its matching school. This checks school-sensitive advice; drain valuation, universal blades, and complete school-specific strategy require other coverage.

Receipts are in `.local/battle-card-qualified/`, one subdirectory per recording. The visual ending review is in `.local/battle-card-deck/fireblade-ending.jpg`.
