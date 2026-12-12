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

### Preparation context in saved hands

The scheduled replay now preserves the Rust forecast's participant IDs, sides, schools,
visible health and own-school pip capacity for each bound planning hand. The evaluator
uses enemy capacity for its existing threat heuristic. Missing school-pip evidence
or invalid counts yield a null reported capacity. Enemy damage before the next
action remains unknown. Older bundled reviewers can still replay with a null
preparation section.

The isolated host in `.local/precombat-capacity/` replayed the Twoface 16:39 opening
hand with capacities 5 for the wizard and 9 and 7 for the enemies. Changing only
the wizard's health to 15% in an offline counterfactual preserved the Fireblade
recommendation. Power Link appeared in the hand as an unmodeled effect combination.
This case does not qualify a survival decision or a live cast.

### Timed damage and healing follow-up

The forecast now decodes supported combinations of direct and periodic damage
to one enemy or the whole enemy team, and direct and periodic healing to the
caster. Unrecognized riders leave the card unmodeled. The score considers one
average prospective tick and clamps healing credit to missing health. Only
immediate damage enters immediate kill checks. A heal attached to an attack
earns additional urgency under the evaluator's low-health policy. The raw
receipt preserves the full duration and total independently of the score.

The release reviewer replayed the 16:39 Twoface hand at ten HP values in each
of two pip scenarios. With recorded enemy capacity 9 + 7, Fireblade won at
2,266 HP and Power Link at 2,265 out of 5,034. Setting both enemies' pips to
zero moved the switch to 1,510 HP. Only full health with the original pips
was observed in this frame. The other cases are counterfactuals. See
`.local/twoface-periodic-replay/sweep.json`. The review did not observe a cast,
tick timing, survivability, or an enemy response.

### Colossal and the Twoface opening hand

The Rust reviewer ranks one damage-enchantment target at a time against the
best unmodified play, using the same observed hand, profile and opponent set.
The preparation receipt identifies both spell instances and requires a fresh
observation of the replacement card before casting. It only compares cards
playable this turn. A grayed Dragon can therefore remain in hand for later.

The raid planning read in `.local/w101-coach-hand-binding-01/raid-planning/backend/operations/64aff0c47e5c4701878ec42d0d696926/ui-result.json`
contains Fire Dragon template 921541606 enchanted by Colossal template
485049421, with 677 immediate damage and 572 over three rounds per opponent.
The unenchanted Twoface template shows 540 and 435. Each component gained 137.
Applying that split to Power Link predicts 192 immediate and 482 over three
rounds, with the original 40 self-heal and 240 over three rounds. The archive
search found an enchanted Dragon and no enchanted Power Link in the sampled reads.

Release replay receipts in `.local/twoface-colossal-replay/` use the recorded
5,034 maximum health and both recorded enemies. At five effective pips the
full-health choice is Fireblade, and at 755 HP the choice is Colossal on
Power Link. With one additional power pip and Fire Dragon enabled, Colossal on
Fire Dragon wins at both health values under the current group-damage policy.
Only the full-health five-pip input was observed. All four choices are offline
projections. Enemy intent, survival, gear modifiers and exact tick rounding
remain unresolved.
