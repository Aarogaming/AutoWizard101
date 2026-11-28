# Handing a solo duel to the Battle card

The existing `w101.battle` card accepts `planMode=rescue`. The player requests the handoff from an encounter already in progress. The host uses its latest restored observation to match the local character to the duel roster. Combat actions and resource observation must be enabled. The card borrows the combat knowledge pack from the host data service and uses the existing scheduler, input lease, countdown and turn reader. The takeover has the card's turn and duration budgets.

## What the card can establish

| Observation | Response |
| --- | --- |
| A numbered, unselected solo hand belongs to the local wizard | Evaluate from current health, cards and targets. Read the hand again immediately before sending input. |
| The player already selected a card or is watching their cast resolve | Observe until a new planning opportunity. When the original round was unknown, seeing a number again alone cannot establish a new opportunity. |
| A hand or choice changes before the first input | Retire the proposal and evaluate the new observation. |
| A fresh, complete hand has no round number | The offline coach can advise. The live action and outcome verifier needs a confirmed round. Zero is an invalid round. |
| A party member joins, the local identity changes, or a target cannot be bound | Withhold the action. Roster order, display names and card position cannot stand in for identity. |
| The action is already in flight | Require correlated evidence for that action before advancing. User takeover and uncertain input release keep their existing priority. |

The general shield model accepts a single visible immediate universal percentage reduction. The Rust reviewer and native card translator check its type, school, target, magnitude and timing. The stress replay leaves damage prevention unknown for historical losses whose cause was unobserved.

## HP policy

Health is evaluated on every planning hand. The early thresholds protect the next recovery opportunity.

| Observed HP | Rust coach policy |
| --- | --- |
| Up to 60% | If a paid setup would make every copy of the strongest currently usable direct heal unaffordable, defer that setup. This comparison requires measured pip balances and spell costs. Free setup can still be useful. |
| Up to 40% | When enemy pip pressure reaches the evaluator's six-effective-pip threshold and a usable direct heal is available, defer optional setup. Heals, shields and attacks still compete on their merits. Enemy pips do not identify an incoming spell. |
| Up to 20% | Give priority to a verified immediate victory or usable immediate healing. The emergency test is inclusive. An active no-healing boss rule excludes emergency healing credit. |

Known encounter danger and independently supplied damage stress can affect a decision above these thresholds. Where a recording lacks numeric costs or pre-action damage, the corresponding reserve or victory guarantee remains unknown.

In ten Twoface-derived checks, the same 2,013/5,034-HP hand picked Power Link with the recorded enemies' 9 and 7 pips, and Fireblade when both enemies were given zero pips. At 850/1,300 HP (65.4%), independent damage stress also changed Fire Dragon to Power Link. When acting first, that choice survived 21 of 21 historical losses versus 19 for Fire Dragon. When acting second, both survived 19. All 108 broader forecast checks passed again. See `proactive-20261128T023300Z/receipt.json` and `run-20261128T023300072348Z/receipt.json`.

The emergency baseline is at or below one fifth of observed maximum HP. On Luke's 5,154-HP sheet, 1,030 HP triggers it and 1,031 HP is above it. A credible incoming lethal threat can warrant recovery earlier. Unknown incoming damage remains unknown. Historical health losses exercise both action orders and carry no frequency estimate for the current enemy.

The subsequent read-only party recording reported the bound owner's HP as 5,144/5,144 across 32 planning observations in rounds 1 and 2. That maximum would put the threshold at 1,028 HP. The discrepancy with the older sheet is enough to matter at the boundary. Its cause is unknown. The solo reviewer withheld advice on the two-player hand. See `latest-party-check.json` alongside the offline receipts.

In a second party duel the same owner's first seven planning windows showed 4,578, 4,352, 4,086, 4,086, 4,086, 4,086 and 3,721 HP, all out of 5,144. This provides a real example of why to reassess from each hand. The intervening rounds have neither a constant loss rate nor enough evidence to attribute all damage. The measurements are grouped by duel and round in `observed-hp-by-duel.json`.

In an emergency, compare an immediate fight-ending hit with an immediately usable self-heal. A single defeated enemy in a surviving group, deferred damage, a critical hit that might occur, and future healing ticks are insufficient to claim survival. The native translator now credits only the direct component of a self-heal to the current action. The existing native Fire fallback can still recommend Satyr as ordinary recovery above the emergency threshold.

On a Twoface-derived hand with Fire Dragon made playable, the Rust coach picked Power Link at 1,006/5,034 HP and Fire Dragon at 1,007/5,034. At exactly 1,000/5,000 HP it chose Power Link. At 850/4,000 HP it ordinarily chose Fire Dragon. Under the independent loss samples, Power Link improved survival from 19 to 21 of 21 in the act-first branch. Both plays survived 19 when acting second. These are counterfactual decisions on the same hand. A recorded fight ending in a particular play is separate evidence.

## Offline conditioning

The deterministic forecast challenge used four archived hands and fifty variations, each with and without the survival policy, seed `20261127`. All 108 forecasts matched their expected result. They include one HP, one to four opponents, shuffled rosters, an absent round, a false zero round, grayed or already selected cards, delayed healing, limited shields, incomplete hands and contradictory duel identity. These are single-hand forecasts. The suite has no measured unattended battle win rate.

- At 173 HP the saved hand produced Satyr among the decoded cards. Assuming the heal resolved first, Luke survived all 21 historical loss magnitudes. Acting second, he survived 15. One card was unreadable.
- At 160 HP the coach chose Wild Blade among the decoded cards. Two unreadable cards prevented verification of the best overall play.
- Fire Dragon remained the same suggestion with and without a round number on the complete 1,006-HP hand. The saved-hand Battle card also withheld its suggestion on selected, incomplete, invalid-zero and missing-duel variants. The Night Orb party hand exercised the solo exclusion.
- The native scheduler regression starts during the player's submission on round 17. It sends exactly one action on round 18 and finishes on a corroborated victory in the fixture.

Local evidence is under `.local/battle-rescue-checks-20261127/`. The seed, reviewer digest, individual inputs, expectations and dispositions after the 20% rule are in `run-20261128T021626768169Z/receipt.json`. The eight cutoff forecasts and their enchantment targets are in `cutoff-20261128T021626Z/receipt.json`. The final proactive policy passed 51 evaluator tests, 15 reviewer tests and 6 coach tests. The 218 focused native tests used the existing isolated build target that omits the unrelated Diego and quest-travel fixtures. The shared-branch code commits are `137d0c4d` (emergency), `ba2324a6` (takeover) and `c489a557` (early recovery). Each code change passed the repository gate on its isolated snapshot.

## Enemy pip pressure in a recorded hand

The saved-hand reviewer now accepts the pip names emitted by both the running observer and the archive converter. Previously the live observer's lowercase names caused the reviewer to lose the enemy threat estimate. An Ice opponent with two regular pips and one power pip had four effective pips for its own school. Its shadow pip stayed separate. An incomplete balance or two conflicting names for the same counter leaves the estimate unknown.

On the same Twoface-derived hand at 40% HP, enemy balances of nine and seven effective pips led the coach to choose Power Link, which both attacks and heals. With both enemies at zero, it chose Fireblade. Both recorded formats produced the same choices. The 16 reviewer tests passed. See `raw-pip-qualification/receipt.json` under the local evidence directory and commit `32ca640f`.

## Party recording and recovery

The one-hour read-only session ending at 02:48 UTC on November 28 captured four clips with verified exits and video. One passed the combined video and backend check. In three clips a stale final reading ended the backend sequence even though the observer confirmed cleanup and the video could continue. Luke reached 1,504/5,144 HP (29%) during the third clip. These party observations provide health and pressure examples for replay.

The repaired recorder requests a fresh sequential observation for the same client after this recoverable failure. Replaying the four original clips' operation receipts qualified all three stale windows for a refresh. Twelve completed windows and the cancelled window did not request recovery. All 69 focused recorder and observation tests passed. The next one-hour paired watch armed at 02:50 UTC. See `raw-pip-qualification/recorded-recovery.json` and `raw-pip-qualification/live-recovery/watch.json`.

The first clip from the repaired build captured 12.5 seconds through verified exit with both video and backend evidence. Two planning observations bound Luke in round 3 at 4,900/5,144 HP with two effective pips, facing one opponent at 120/2,240 HP with eight. Both reads returned three cards and rejected four card controls on their effect type. The incomplete hand produced no recommendation. This clip ended without a stale window. The observer sent zero inputs.

The second clip exercised recovery live. After 60 UI tree readings, the first observer reported stale state and confirmed cleanup. Its successor observed a fresh tree from the same client 2.02 seconds after the last tree of the first window. It had collected another 43 trees by the time of the check. Both windows belong to the same encounter recording. See `raw-pip-qualification/live-window-refresh.json` and the two timestamped observation streams in `live-recovery/clip-002`.

## Remaining live qualification

A complete planning hand from a current solo duel is needed to compare the recommendation against the client's visible cards. A later bounded cast needs its own observed outcome, followed by a verified terminal and safe return to Idle. This work issued zero game inputs. Mixed-party takeover, an unnumbered live cast, and a general safe landing after defeat remain unqualified.
