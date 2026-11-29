# Sea Chicken battle readiness and prediction replay

The live scheduler checked the Sea Chicken visit against Luke's current window. It returned `same-build-paired-planning-evidence-required` before taking focus or sending movement. The observed ship deck, quest and native Idle come from the read-only session `.local/battle-learn-20261127-024931/read.json`. The admission result is in `.local/battle-prediction-e2e/ship-preflight/visit-receipt.json`. No encounter or victory was recorded.

On client build `12fe6958`, 445 saved hand-visible observations yielded zero accepted cards, participants or matched duels. The older Twoface hands establish that the planner can consume qualified data. They cannot establish that the new reader recognizes Luke, an opponent, and a playable card simultaneously. The next qualifying sample needs those three subjects and the duel and round from the same observation. An image alone can locate a card but does not establish turn ownership.

## Running the reviewed paths

Build the Rust reviewer using `cargo build --offline --release -p maelstrom-fallback --bin maelstrom-combat-log` before building the native host. The native project copies the release reviewer when present. In an owned battle the host pins that binary, binds its output to the observed hand and time, and only accepts a ranked area attack that the native planner independently allows. A receipt records unavailable advice. Accepted input records a dispatch. Attribution requires a matching later observation of the actor, turn, card, target, time and outcome.

The native replay command is `--replay-combat-log WORKSPACE CAST_REPORT OPENINGS_REPORT FOLLOWUP_OBSERVATION_OR_DASH RUST_REVIEWER DATA_ROOT`. The saved Fire Dragon turn and three opening hands completed through the scheduler. The openings yielded 19 card evaluations in total. HP changes over a round remain observed intervals whenever other damage sources cannot be separated.

The ship entry is `--w101-sea-chicken-battle WORKSPACE HWND PID START_TICKS WIZARD_OWNER NEW_OUTPUT [--planning-evidence SNAPSHOT]`. Supply a native combat observation with the original paired worker result and timestamped trace beside it. The admission check runs before opening the control scope. Entry then requires independently observed deck pose, heading and enemy label. This approach and the post-battle return remain unqualified live.

## Verification

- Saved scheduler replay receipt: `.local/battle-prediction-e2e/replay/operations/ffee761a52a641d292d3c760a9ba4116/receipt.json`.
- Normal Rust prediction, native hand review and preview produced seven pixel-checked arrows in distinct archived encounters. Three ambiguous images withheld the arrow. A one-tick time mismatch also withheld it. See `.local/battle-prediction-e2e/overlay/receipt.json`.
- The native Release build passed with warnings treated as errors. The focused native battle suite uses the existing local test-build exclusion for the separately broken quest travel and Diego test files. See `.local/battle-prediction-e2e/prediction-final.trx`. This is a focused suite only.

## Offline one-turn stress replay

Run `maelstrom-combat-log --scenario-hand <planning-read.json> <observed-health-deltas.json>`.
The read must bind one wizard and a solo planning hand. The second file lists
unique same-wizard duel/round observations with before/after HP and signed net
loss. The game-neutral round resolver replays immediate effects in both
initiative orders. The adapter enumerates supported cast/target combinations
and each verified-castable enchant target, including enchanting one card and
playing another. Pass is a comparison branch. Discard/draw, fleeing, enchanting
a grayed card for later, enemy spell attribution, and unrecognized effects
require further evidence. Calibrated stress does not modify the live policy.

The four receipts at `.local/twoface-colossal-replay/hp-*-scenario.json`
contain 16 branches with the original castability and 27 with Dragon enabled.
Each was evaluated at 5,034 and 755 HP with 39 recorded deltas and both
initiative orders. Only the full-health five-pip hand was observed. At 755 HP,
Power Link and Dragon each survive 35 of the 39 stresses regardless of order.
None of these observations falls in the 755–794 band where a timely 40-point
heal changes survival. A synthetic 775-loss test demonstrates that boundary.
The four largest deltas are net losses, so shield eligibility and the number of
hits are unknown. Damage over time is scheduled, and healing over time is
reported separately without credit toward immediate survival.

The evaluator suite separately exercises urgent healing, Tower Shield against
a bladed eight-pip opponent, blade setup against heavily warded opponents,
stronger trap selection, boss cheat prohibitions, and a wand hit to remove a
ward. These are synthetic practice checks. The Twoface hand contains neither
a shield nor a trap.

### Survival-aware Rust recommendations

Supply `--survival-samples <historical-losses.json>` after the optional profile
on `--predict-hand`. The offline scenario runner also returns this decision
beside the baseline. Validate same-wizard round pairs, exclude the hand's
entire duel, then evaluate each distinct immediate heal with the shared round
resolver. Prefer the highest survival count in the worse initiative order,
then the better order. The existing coach chooses the card, target and enchant
among tied candidates. No survival inputs are enabled in live dispatch.

In the Twoface round-one comparison, 18 of 39 rows belonged to the replayed
duel and were excluded. The 21 remaining historical stresses gave equal
survival for Dragon and Power Link at 755 HP and at full HP. With Dragon
enabled and HP set to 850, the choice changed from enchanted Dragon to
enchanted Power Link. Acting first improved survival from 19 to 21 of 21.
Acting second stayed at 19. These are resolved-cast stress cases, without a
known incoming spell, accuracy outcome, gear modifier or first HoT tick.
See `.local/survival-coach-review/comparison.json`. The independent Night
Orb holdout covered 90 trees, 49 planning samples, two friendly player
candidates per hand, and zero recommendations in either configuration.
See `.local/survival-coach-review/night-orb.json`.

### Interactive-desktop preflight and planning-hand retry

Start live observation on the signed-in user's interactive desktop. The default
for wizwalker-check, wizwalker-watch, ui-tree-watch and facts-watch is to search
again for one visible WizardGraphicalClient and pin its process start time,
PID and window handle. Omit all three identity flags for discovery. An explicit
identity stays pinned. An empty inventory after refresh is inconclusive and is
reported as interactive-desktop-unverified; rerun from the interactive desktop
before drawing conclusions about client availability. The CLI cannot move its
own process across a Windows desktop boundary.

November 27: build 12fe6958 exposed the planning and hand controls, but the
active source-only deimos-development-df2283f layout rejected every card and
participant in the 60-second retry (84 invalid card pointers, 26 participant
type checks across 13 planning samples). With no accepted owner set or existing
anchor, the observer did not enter the duel lookup. The compatibility draft
explicitly leaves several spell fields unverified. No recommendation was bound.
The fixed-slot alignment overlay would not test a Rust recommendation.
See .local/nightorb-owner-review/arrow-retry-7396ae63a0094cbcbe9feb36253c731a/planning-diagnostics.json.
The updated executable was also tested without supplied identity: it attached
to PID 43140, completed 15 tree reads and restored the observer.

## Patched-build seven-card reader and multiplayer check

The build-specific control layout restored card instance reads. A first 90-second paired run
(reader-check-d16aaf03d2d649bfbdcaa5a9117c5da0 under .local/nightorb-owner-review)
read Colossal instance 2174609, template 485049421. The runtime also identified the exact
derived participant and spell-template types. The reader now recognizes those types on this
image and layout while retaining its health-label and stability checks. Selection remains unknown.

The original seven-card screen has two visible Colossals but no historical backend IDs.
The synthetic seven-card regression checks duplicate-template identity, a tiered template,
and a HUD-matched derived participant. The live follow-up used another encounter:
active-hand-04dcb0ec5f144930b3a5be1cb800cfa9/encounter.json in the same evidence directory.
Seventeen planning snapshots carried seven card IDs and seven combatants. Fireblade
instances 2177347 and 2177220 shared a title. In hand.jpg (52 s), Luke's nameplate
and globe match 3430 HP, his plate reads 3430/5179, and that unique pair belongs to
the same owner ID 1688849862594384 as the Night Orb caster. Primordial is visibly
hovered. The planning countdown is not a round number. The duel-manager lookup has
no reviewed binding for this build, so the current round and a round-bound recommendation
remain unknown. No coach arrow was displayed and no game input was sent.

The Release build passed with warnings as errors. The combat reader, duel reader and UI
worker suites passed 24, 17 and 89 tests respectively. The project board reported existing
overlaps on JobDeckHost.cs and W101MenuRecognition.cs outside this change.

## Current-build round reader, November 27

The patch-specific planning-window load and the manager constructor independently point to
the same slot in the installed 12fe6958 image. The reader checks the image, site bytes,
constructor, vtable, stable duel map, roster and turn fields before reporting a match.
The new regression reads two successive rounds from one owned duel and rejects the
previous build's vtable on the patched image.

The interactive read-only capture in .local/nightorb-owner-review/round-check-4d8a222447e347c9a77b304460f07192
reported seven planning observations of round 6. Each included Luke's owner 1688849862594384
in duel 2454743271896020283. The client's CombatResolver records independently confirm
rounds 5, 6 and 7 at 17:27:03, 17:27:57 and 17:29:05 local time. Only round 6 was captured
in planning by the repaired reader. The observer restored its hook and confirmed cleanup.
Its final scheduler receipt flagged stale UI state, so its next backend window did not start.
The video completed. Input sent was false.

The Rust --predict-hand check on the unmodified three-player roster returned exit 1,
"Recorded planning context is incomplete or ambiguous". Two card instances were read and
both checked flags were unknown. No recommendation was displayed. See round-review.json,
planning-input.json and encounter.json in that capture. The unfiltered shared Release build
had nine errors in two unrelated progression files. The live qualification build excluded
those in-flight files and used the committed capability router, with zero warnings or errors.
