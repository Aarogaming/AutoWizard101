# Paired live combat binding

On November 21 at 11:20 a.m. Eastern, Maelstrom recorded the selected
Wizard101 window while the owner played. The reviewed observer and game
video completed with exit code 0. The observer restored its hook and
disconnected. Maelstrom sent no game input.

The [local capture directory](../../../.local/combat-paired-qualification-5e7829f7/)
contains the command arguments, clock anchor, exit-code packet, the
combat UI receipt and a 45.24-second clip with 2,640 decoded frames. No video
frames were rejected by the encoder queue. The backend saved 45 UI trees
and 178 loading samples. The shared clock anchor permits comparison between
the two streams without treating their observation times as identical.

At 11 seconds the game shows Luke's planning hand and the two named enemies.
At 38 seconds the screen shows the target-selection prompt and highlights
Luke's pedestal. At 42 seconds the duel is resolving. The backend planning
and hand flags alone do not distinguish the targeting phase.

Across 29 visible-hand samples, the backend returned 165 candidate card
records representing six distinct template names. It returned zero
combatant candidates. All 87 participant rejections occurred at
`CombatParticipant`, after the containing `CombatantDataControl` matched.
The 29 card rejections independently occurred at `SpellTemplate`.
Treat both counts as repeated observations across the capture.

The exact client image contains the class names `ClientCombatParticipant`
and `TieredSpellTemplate`. The updated diagnostic records those alternatives
only when the existing type read encounters one of them at the corresponding
stage. Static string presence does not establish which type the live pointer
references or that the other layout fields agree.

## Variant and field checks

The second observer pass detected `ClientCombatParticipant` on all 12
participant rejections and `TieredSpellTemplate` on all 10 template
rejections. Both exit codes were 0. The video argument was placed incorrectly
for this attempt, so the encoder ran for 45.28 seconds instead of 25.
The resulting clip was moved into
`.local/combat-type-qualification-38aa6cc6/video/` for review. A later
attempt had no live hand and its video process refused the already-existing
output folder. Those two attempts do not qualify field offsets.

The corrected paired holdout is
`.local/combat-paired-holdout-f52b80f7/`. The video saved 1,448 decoded
frames in 25.09 seconds with no encoder-queue rejection. The backend saved
25 trees and 99 loading samples, including 19 visible-hand samples.
Both processes returned 0 and the hook was restored and disconnected.

The holdout admitted the exact runtime types on build `818dbe66`.
All 57 participant reads reached the field validator and stopped on a
noncanonical Boolean. There were no accepted combatant records. The 38
remaining spell rejections reached `SpellEffect`. This narrows both
failures without treating any unfamiliar effect as ordinary damage.
The next diagnostic distinguishes the participant player flag from the
health-visibility flag. It preserves the exact representation check and
exports no field bytes.

The final offline verification passed 223 native checks and 102 Python
checks (19 field-reader, 83 UI observer). Formatting, analyzer, syntax,
source-pin and release warnings-as-errors checks also passed.
The final 12-second backend-only probe
(`.local/combat-flag-qualification-a27128d5/`) produced 12 trees and 48
loading samples, with no open combat hand. It exited 0 and verified hook
restoration and disconnect. It did not exercise the new flag diagnostics.

The cast prerequisite remains open. The current screen can show Luke,
enemies and target highlighting. There is no corresponding verified
combatant record, round binding or qualified input geometry yet.
Maelstrom sent no keys or clicks and did not flee or consume a potion.

## Later encounter recording and visibility evidence

The next encounter recording began during the opening dialogue and
showed the first hand and resolution. It ran for 60.10 seconds with
3,495 decoded frames and no encoder-queue rejection. It is retained in
`.local/combat-encounter-pair-c8ddfd2c/`. Two additional clips in
`.local/combat-encounter-continuation-45cf27fd/` saved 3,530 and 3,541
decoded frames. Each pair exited 0 and the backend confirmed hook
restoration and disconnect. There are gaps between clips, and the last
reviewed frame still shows active combat.

All 168 participant failures across these three clips came from the
health-visibility flag. The player flag did not fail its representation
check. This gives a repeatable failure stage, without qualifying the
player flag's semantics or any participant identity. The raw UI tree
shows that the actual visible health label is a child of the combatant's
`BackFrame`. The revised observer can retain that displayed numeric
value under the combat opt-in and associate it with the structural
combatant index. It still rejects malformed participant-memory fields.

The continuous screen recorder now accepts up to 600 seconds. Longer
video verification retains the one-thread decode limit and has a
duration-based timeout. The backend remains capped at a minute per
attachment. The retained live clips were captured with the prior
one-minute screen limit, so a full-length capture and live UI-health
read remain to be checked.

The updated recorder, UI observer and combat checks passed 233 focused
native tests. The observer fixture suite passed 84 Python tests. The
video verification budgets for one, five and ten minutes were checked
offline, with no claim of a live ten-minute capture.

## Full encounter recording

The source-build command below starts both streams for one selected window.
It writes `recording-ready.json` after the first video frame and the
backend's first observation. Begin the encounter after that signal.
The video stays open between backend windows. Each replacement observer
starts after the previous observer's receipt, so backend gaps remain
visible in the timestamps even when the video is continuous.

```text
Maelstrom.exe --record-w101-encounter WORKSPACE HWND PID START_TICKS 600 NEW_OUTPUT_DIRECTORY
```

Creating `stop.request` in the output directory ends capture and drains
the encoder and active observer. Otherwise the configured allowance ends
the recording. The original live checks used 600 seconds. The encounter
command now accepts up to 1,800 seconds for a longer fight. The ordinary
external video command still has its ten-minute maximum.
`encounter.json` retains all observer receipts, capture
status and stop reason. A failed backend window after readiness stops
backend rotation and preserves the running video.

The focused build passed 61 tests, including serial observer rotation,
termination of rotation on cleanup failure, and the video-inspection
budgets. The uninterrupted recording still needs a live encounter
that begins after the readiness signal and ends before the stop request.

## Complete Albino Lasher encounter

On November 21 at 12:28 p.m. Eastern the owner played an encounter in The
Hive after both recording streams signaled readiness. Maelstrom recorded
from before battle entry through the Victory banner and the return to
exploration. The owner signaled the end and the recorder exited 0.

The retained run is `.local/combat-full-encounter-4696b3df/`. Its `encounter.json` records
the requested stop, successful video finalization and both observer
receipts. `video/capture.mp4` is a single 117.61-second recording at
2544 × 1372. All 6,609 submitted frames verified, with zero encoder queue
rejections. Capture delivered 56.19 fps on average. The 95th-percentile
frame gap was 22.22 ms, and the longest gap was 200.00 ms.

The video shows exploration at 0:01, a planning hand at 0:25,
Fire Dragon resolving at 1:24, and Victory plus completion of the amulet
objective at 1:38. The new objective to talk to Yulric Swiftstrike is
visible at 1:41. The full-resolution comparison frames are
`health-25.png` and `health-74.png`, and the victory frame is
`review-98.jpg`.

Two serial observer windows produced 118 UI trees, including 14 visible
hands. The last tree in the first window and the first tree in the second
were about 2.03 seconds apart. Both receipts confirmed hook restoration
and disconnect, including the second window stopped by request.
Maelstrom sent no game input.

The displayed-health reader matched the screen in both reviewed hands.
The two Albino Lashers each showed 2,585 of 2,585. Luke showed 5,073 of
5,073 near 0:25 and 4,427 of 5,073 near 1:14. The structural indices for
the same three displays changed from 63/64/65 to 61/62/63 during the
first planning window, then returned to 63/64/65 in the later hand.
These indices locate controls within a single tree. Persistent wizard,
enemy, and target identity still require separate binding. The original
participant decoder rejected 45 records on the health-visibility flag and
accepted none. The health labels supply independent evidence for replay
and leave addressed casting gated.

## Boss holdout and seat replay

The next live recording is `.local/combat-full-encounter-ea10dbc4/`. The
original 600-second cap stopped recording during a targeting prompt against
Interrogator Rentenius. Victory or defeat is unobserved. Video finalization
verified 32,704 frames over 600.22 seconds, with 54.49 delivered fps on average,
a 27.78 ms 95th-percentile frame gap, and zero encoder queue rejections.
Ten observer windows yielded 590 UI trees, including 271 visible hands.
All ten confirmed restoration and disconnect. Maelstrom sent no inputs.

The offline matcher projects the planning UI into the recorded client area.
Each independently labeled HUD seat must intersect exactly one visualized
container and agree with its linked current and maximum health labels. The
wizard name must match the independently identified self seat. Subject IDs
are scoped to the reviewed encounter and seat. UI indices remain local to
the paired snapshot. Empty or ambiguous positions do not bind.

The complete Albino Lasher encounter supplies duplicate-name enemies at
0:23, 0:25, and 1:14. The boss holdout supplies separate reviews at 0:18,
4:10, 5:00 and 9:50. The red Cave Crawler seat is empty in the last two
frames. The purple Rentenius seat and the green Luke seat retain their own
bindings while their snapshot indices shift. These observations qualify
paired replay under this layout. The game reader still lacks independent
live wizard, duel-round, and client click geometry qualification.

The final focused suite passed 259 checks and the full suite passed 3,850,
with both saved battles enabled. Receipts are
`.local/w101-combat-seat-and-long-encounter.trx` and
`.local/w101-seat-long-encounter-full.trx`. Scoped format and analyzer checks
passed. The
recording tests also cover admission up to 30 minutes and a bounded video
verification budget for 20- and 30-minute files. The longest live
verification so far is the ten-minute boss capture.

Keep the native recording for health, card, name and target labels. Use
downscaled copies with the same timestamped annotations for degradation
replay. Test real lower-resolution sessions separately because the client
can reflow HUD elements when the viewport or UI scale changes.
