# Sorcery Stones offline swap planner

The [Wizard101 player guide](https://www.wizard101.com/w101playersguide/sorcery-stones)
documents a rising stack, adjacent swaps and straight matches of three or more.
The [KingsIsle WizardBlox description](https://apps.apple.com/us/app/wizardblox/id354052015)
documents horizontal movement for the mobile adaptation. Horizontal ordinary
block swaps are the initial PC replay scope. The exact PC cursor footprint,
empty-cell swaps and special-block rules need current-client evidence.

The planner accepts a settled, labeled grid. It simulates horizontal swaps of
two ordinary stones, counts each stone once when lines intersect, and prefers
clears that relieve the highest contiguous stack. Empty and blocked cells
interrupt matches. Unknown or moving tiles, malformed grids, and visible
matches defer the next proposal. Live score, cascades, cursor position and
input ownership require separate evidence.

The offline fixtures exercise intersecting clears, a high-stack clear versus
a larger low clear, rising or falling data, unknown tiles, blocked swaps and
malformed boards. The next qualification needs a saved PC selector, a settled
game board, and a known swap with a changed score or independently observed
clear. Use the existing countdown, fairgrounds owner and Idle cleanup.

All 3,449 native tests passed. Scoped formatting, analyzers, and the board
validation passed. No Wizard101 session was opened for this qualification.

## Archived PC image replay

Two frames from a [recorded PC game](https://www.youtube.com/watch?v=IuFPPKLk5gE)
provided independent examples of readable ordinary stones and bright clearing
effects. The 480 × 360 reference shows seven columns. The information panel
directs the player to switch the blocks inside the cursor frame, and the
outlined frame spans a horizontal pair. Current Tiny UI click coordinates
still need calibration.

The reader samples declared cell centers at the frame's annotated rise phase.
It separates empty cells, individually matched ordinary faces and uncertain
cells. Uncertain glare or artwork withholds a move even if the caller marks
the frame settled. Geometry outside the source frame is rejected before
sampling. Timing and automatic grid location remain open.

Set `MAELSTROM_SORCERY_STONES_REPLAY` to
`.local/sorcery-stones-reference-20261121` to exercise both retained images
in `ReplaysOrdinaryTilesAndRejectsClearingEffectsInPcFootage`. The source
files are `hq2.jpg` (ordinary tiles) and `pc-sorcery-stones.jpg` (clearing).
All 3,450 native tests passed with these frames enabled. Scoped whitespace,
analyzers and board validation passed.

## Rising-board proposal gate

The gate compares two timestamped grid reads from the same target and context.
The labels, pitch and horizontal alignment must agree, and the observed rise
must stay within a small fraction of a cell. A proposal carries the midpoint
of the selected horizontal pair in the latest image. Duplicate, stale or
future timestamps, changed cells, unknown stones and large phase shifts
withhold the proposal.

The test traces use synthetic timing and phase shifts. They verify the replay
contract. Measuring the current client's rise speed, locating the grid in
live capture and verifying a click outcome remain separate milestones.

All 3,461 native tests passed with the archived images enabled. Scoped
formatting and analyzers passed.

## Shared capture visit replay

The shared fairgrounds visit now accepts a named board capture with its own
selector, instructions, Play, board and exit controls. The Potion Motion
runtime uses this path. The Sorcery Stones fixture exercises selection, one
Play, recording, board close, High Scores close and observed Idle under
the same scheduler lease. The missing-exit fixture withholds Play when the
instructions frame cannot supply a close control. A supplied input receipt
and the later observed board remain separate evidence.

Current Sorcery Stones instructions and gameplay frames are needed to
qualify the live panel reader and expose the capture command.

All 3,467 native tests passed, including the capture-visit fixtures and
archived board replay. Scoped formatting and analyzers passed.

## Archived gameplay panel and close

The gameplay reader uses manually labeled title, Score, Info and Level
anchors to identify the panel and bound a search for the red close disc.
The shared close matcher must see the X in the image before the reader
publishes close bounds. An absent or duplicated label withholds the panel.
Covering the red X preserves panel recognition and withholds the control.

The replay ran against `hq2.jpg` at 480 × 360 and `maxres2.jpg` at
1280 × 720 with horizontal padding. They depict the same level-four board.
The source hashes are `0fe740847ccb09ae9b2658318c93e2e781db31cec5473f1afb296a562090e91b`
and `c01ae23e44e227991f4c4b29a3f30a46c1b5b7a2549cb12967a4876660a89fe2`.
This checks panel and close localization across two encodes of the archive.
Current-client geometry, native OCR, and the instructions and High Scores
panels still need their own evidence. This reader is available for replay
and has no live CLI binding.

All 24 focused native Sorcery Stones tests passed with both archived board
cases enabled. Scoped whitespace and analyzer verification passed. The first
sandboxed VSTest run timed out during its local test-host connection. The
offline rerun with local IPC permitted completed. No game input was sent.

## Native OCR score replay

The standard menu OCR missed the title and gameplay labels on the archived
video stills. The focused color and threshold probes did too. The current
gameplay recognition test continues to use annotated HUD anchors.

A bounded read of the calibrated score strip with the existing Windows OCR
engine, a black-ink mask and white padding returned 82,174 on both encodes
of the level-four board. It read 83,411 on the clearing frame
`pc-sorcery-stones.jpg` (SHA-256
`92bba60e71c3c914282faf688dc8a15cd48ad65588f5a473c77d4e6ee12422d0`).
The reader accepts one spatially coherent row of eight ASCII digits. It
withholds incomplete rows, letter substitutions, overlapping boxes and
digits split across rows. The 1,237-point difference is an observed display
change in archived images. The source has no owned input receipt to
attribute the change to a particular swap.

Calibration supplies the crop explicitly. Current HUD and score geometry,
instructions, High Scores, and live action and result verification remain
open. The raw experiments are retained under
`.local/sorcery-stones-reference-20261121` in `offline-ocr-a315858e.json`,
`focused-ocr-20261121-0646`, and `score-ocr-20261121-0646`.
All 40 focused native Sorcery Stones and shared OCR tests passed. The full
native suite passed all 3,473 tests with these archived score replays enabled.
Scoped formatting and analyzers passed. No Wizard101 session was attached.

## Single-swap outcome replay

The result check binds the accepted, released scheduler receipt to the
expected proposal and the pre-swap image. A newer, fresh image must show
the same visit, grid and level, a score increase, and the ordered column
survivors predicted by the horizontal swap and its clear. An unsupported
or interrupted column, ambiguous cell, or possible new row leaves the
result unverified. This check emits replay evidence, including the
release-to-observation interval, without requesting more input.

The synthetic positive case removes a horizontal triple, settles the
surviving stones, and reports a 50 ms interval. Fault fixtures cover
unrelated score increases, board-only changes, changed context or level,
rejected and unreleased input, unchanged image bytes, stale clocks, and
clear effects. The 1,250 ms receipt window and rise limit are replay
bounds. Current-client timing and cascades need separate evidence.

All 48 focused Sorcery Stones tests and all 3,493 full native tests passed
with the archived images enabled. Scoped formatting and analyzers passed.
No game input was sent.

## Rising-grid alignment from archived encodes

The replay reader can now refine an annotated grid's vertical origin. It
checks thirteen offsets within three eighths of one cell. The winning offset
must have at least twelve ordinary stones, at least three ordinary stones
for each unknown, and a clear advantage over a distinct offset. A winner at
the search boundary leaves the phase unknown. The read retains the actual
cell labels, including unknowns, for the existing two-frame swap gate.

The same calibration found the grid phase in four encodes of one archived
board at 320 × 180, 480 × 360, 640 × 480 and 1280 × 720 with declared scaling
and padding. Each replay identified at least 48 ordinary stones. Unknown
cells still withheld an action in all four. A replay translated upward by
four pixels recovered the shift within 1.5 pixels. The animated clear and a
blank image withheld the phase. These cases exercise geometry and vertical
alignment. Live rise velocity, scene capture cadence and input response
still need timestamped recordings.

The additional sources are `sd2.jpg` with SHA-256
`5a2f0b06be5f15039f9c3b737d768ea730f5017cbcedb3f3fb00c56140333067`
and `mq2.jpg` with SHA-256
`f306e5b3898e8be7524b7c6d333250a987d359f7971defbefa3566a7a6e691c8`.
The four focused replay cases took 13.3 to 37.9 ms each in the test host,
including opening the bitmap and calibrating. See
`.local/sorcery-stones-phase-focused.trx` for the individual case results.

All 53 focused and 3,636 full native tests passed with the Sorcery Stones
archives enabled. The full receipt is `.local/sorcery-stones-phase-full.trx`.
Scoped whitespace and analyzer checks passed. No client was attached.

## Identify unsettled tiles in the saved frame

The enlarged `hq2.jpg` board shows two lifted stones over dark sockets
inside the gold cursor. This explains part of the unresolved palette in
the earlier replay. The reader now marks the affected pair as moving when
both rails and both sockets are visible next to an unresolved tile. It
checks the cursor once after selecting the grid phase. It separately marks
near-white samples in the clearing flash as moving. Both states still
withhold a swap.

The archived 480 × 360, 640 × 480 and 1280 × 720 encodes show the cursor
evidence at zero-based row 10, columns 2 and 3. The 320 × 180 encode and
the frame with one rail covered retained uncertainty there. Ordinary
stone recognition and the two-frame action gate still use their original
thresholds. The visual audit crop is
`.local/sorcery-stones-reference-20261121/tile-audit-20261121.png`.

All 54 focused and 3,704 full native tests passed. Scoped whitespace and
analyzer checks passed. The receipts are `.local/sorcery-stones-animation-focused.trx`
and `.local/sorcery-stones-animation-full.trx`. Current-client motion
recognition and a settled board sequence still need footage.

## Replay verifies the cursor position

The outcome gate now recomputes the pair's midpoint from the same pre-swap
grid used to check the expected clear. The regression shifts the proposed
cursor by one cell while preserving the receipt, score gain and column
outcome. Verification rejects the shifted proposal. The original positive
case still reports a 50 ms release-to-observation interval in replay.

All 55 focused tests passed with the archived frames enabled. The receipt
is `.local/sorcery-stones-cursor-evidence.trx`. Live cursor calibration and
swap response time remain open.

## Repeated pixels with newer timestamps

The two-frame proposal now requires distinct image hashes. This rejects a
cached board reported with a new timestamp or rise offset. Replay covers a
case-insensitive same-hash mismatch and positively verifies the existing
distinct-image proposal. See [transition evidence](W101-VISUAL-TRANSITION-AGREEMENT-01.md).

## Confirmed settling after a swap

The single-clear replay now requires a second frame showing the same score,
level and surviving stones after the owned release. Both outcome images must
differ from the pre-swap image and from each other. The existing consecutive
board limits apply to the pair. The receipt still measures first-observation
latency and now preserves the confirmation frame separately. Synthetic cases
exercise duplicated images, out-of-window confirmation, inconsistent rise,
and later changes to score, level or stone layout. Live swap settlement
timing remains unmeasured.

All 99 focused and 3,942 full native tests passed with the saved Sorcery
Stones and Diego images enabled. Scoped whitespace, analyzers and the
warnings-as-errors build passed. Receipts are
`.local/sorcery-stones-two-outcomes-focused.trx` and
`.local/sorcery-stones-two-outcomes-full.trx`.

## Installed score-tier check

The current archive identifies Sorcery Stones as `Soblocks`. Offline checks
passed at all twelve exact threshold values and one point below each. The
first threshold is 6,000. The archived score samples of 82,174 and 83,411
both select tier 7, `Minigame-Table07`. A verified reward or a swap that
crosses a tier still needs separate evidence.
[Installed archive provenance](W101-DECOMPILE-BACKEND-TEST-AUDIT-02.md)

## Settled-board support check

Two agreeing reads can still show a tile above an empty cell. The planner
withholds a swap on that board even when its labels, rise and timestamps
agree. The regression contains a swap that would otherwise clear three.
The high-stack priority fixture now supports every ordinary tile and still
exercises the same choice against a larger low clear. Empty cells above
stacks remain valid. This rule covers the ordinary-stone replay scope.

Scoped whitespace and analyzer checks passed. All 4,018 native tests passed
with the Sorcery Stones images enabled. The receipt is
`.local/sorcery-stones-settled-support-final.trx`. No game inputs were sent.

## Score strip from recognized HUD anchors

The replay reader derives the score strip from the recognized Score and
Info labels. The distance between the labels sets the scale. A crop
outside the frame withholds the reading. The strict digit reader continues
to require one complete eight-digit row. The close glyph is checked
independently and an obscured glyph leaves the score strip available.

The archived replay supplies label annotations for the two encodes of
the level-four board and the clearing frame. The score strip now comes
from the HUD geometry instead of a rectangle supplied to the score reader.
Automatic HUD-label recognition, live timing and score attribution to an
owned action remain unverified.

The focused run passed all 66 checks. The derived strips returned 82,174 in
both encodes and 83,411 on the clearing frame. The three OCR test cases took
12.32 to 62.69 ms each, including image loading, hashing and OCR setup.
The full suite passed all 4,018 tests. Scoped whitespace, analyzers and the
warnings-as-errors build passed. The receipts are
`.local/sorcery-stones-hud-score-focused.trx` and
`.local/sorcery-stones-hud-score-full.trx`.

## Sorcery Stones tile and instructions inspection

The shared selector reader found the Sorcery Stones tile in the second slot
of the upper row on two 2544 × 1372 Tiny UI frames. Both replays exposed
only the named tile and the independently recognized close disc. Covering
the disc left the tile visible and withheld both controls. The clips came
from the November 20 Conjuration visit and the November 21 level-five visit.
Their SHA-256 digests are `fbc31346177174d0b1a9f92fdf8bb55a5fcaa300550ebb797b68cae7cfd44f07`
and `245b0c668da48e649a578809e44db52e963c1ab9e8d5cb2758458631fb8e43fa`.

The source CLI now offers `--inspect-sorcery-stones` for a scheduler-owned
instructions visit. It requires two selector reads with an independent exit
and captures the instructions before attempting to close. The visit cannot
press Play. The synthetic fixture includes a visible Play button and still
dispatches only sigil interaction, selection and the observed close. It
also covers withholding close when the exit is missing. The warnings-as-errors
build, scoped format and analyzers passed. The offline receipts show 132
focused checks on the fresh selector, 14 on the retained selector and 209
after adding inspection. See `.local/sorcery-selector-fresh-20261121.trx`,
`.local/sorcery-selector-retained-20261121.trx` and
`.local/sorcery-inspection-20261121.trx`.

The first live inspection on November 21 verified the native Idle sigil,
waited for focus, and then sent and released the sigil interaction and named
Sorcery Stones selection. It saved the actual instructions but could not
identify the exit from that frame. The coordinator stopped this first
inspection after collecting the evidence, and the owner restored Idle.
The cancelled receipt is `.local/sorcery-live-20261121-225909/inspect.json`.

The live first page confirms that moving the mouse positions the pair cursor,
either mouse button swaps the selected pair, Z advances the stack faster,
and P pauses. The shared Fairgrounds footer contains High Scores, Play, a
page indicator and a separate close disc. For inspection only, the reader
now uses the title and page marker plus the independent close glyph. The
recorded frame passed through the actual OCR and close reader, and occluding
the disc suppressed the control. All 210 focused tests passed in
`.local/sorcery-inspection-recorded-20261121.trx`.

The repaired visit completed at 11:10:43 p.m. Eastern on PID `52208`
with CLI exit 0. A fresh preflight confirmed the sigil, native Idle and
observer teardown. The visit waited for foreground focus before showing
the countdown. It independently recognized Instructions after the named
selection and saved fresh frames. The receipt shows three accepted and
released visit actions, opening the sigil, selecting Sorcery Stones and
closing Instructions. Maelstrom restored native Idle and separately
rechecked it. See `.local/sorcery-live-20261121-225909/retry-inspect.json`
and the `retry-inspect-data/operations/0099c647422d4745879fda95e056edaa/`
directory for the visit, countdown and both Idle receipts. The success
qualifies instructions capture and exit at the current Tiny UI layout.
Board capture, High Scores and a verified swap remain open.

## Repeat inspection and card generation

The shared Play artwork detector passed on independent recorded frames.
Occluding Play withheld its visibility fact and preserved the close glyph.
Occluding the close glyph withheld the click while preserving Play visibility.
In the live retry `054cba790b6444c684c139a18801936c` the reader emitted the
Play visibility fact and the close control. The visit closed Instructions
and independently confirmed native Idle at 11:26:28 p.m. Eastern. The shared
selector recognized all eight labels. Play visibility did not authorize a
click. The receipt is `.local/fairgrounds-live-batch-20261121-231707/sorcery-retry/visit.json`.

`--teaching-link-fairgrounds` produced an editable, undealt selection draft
and observation replay from the original successful Sorcery Stones visit.
It verifies the scheduler completion, released clicks, matching saved images,
changed scene and independent Idle recheck. The selection graph requires a
verified control and a proposal-bound outcome. Its first offline replay on
the original visit passed. On a later captured visit, the 13.9-second entry
exceeded the draft's original 11.9-second deadline. The source now applies the
same 15-second active bound to the exported graph and imported evidence. The
exporter credits only the interval between consecutive verified loading frames
from the same visit. The revised original graph passed against the slower
recording as a regression, with 1,688.9 ms of confirmed loading excluded.
Live Fairgrounds visits also request another capture immediately when the
client reports an observed loading transition has cleared. That signal grants
no click. A fresh visual scene and verified control still govern dispatch.
Both original results remain under `.local/fairgrounds-live-batch-20261121-231707/`.

## Grid guide from the HUD

The archived PC reader now derives a seven-column, fourteen-row phase-search
guide from the spacing between Score and Info. Replay passes the annotated HUD
words through the existing panel recognizer and uses its guide directly. No
per-encode tile-center or pitch annotation is needed. The guide only seeds
the image-based phase search. The palette still comes from the reference
board, and unreadable cells retain their uncertainty.

All four encodes of the same archived board passed at 320 × 180, 480 × 360,
640 × 480 and 1280 × 720, including their existing horizontal padding. Each
found at least 48 ordinary stones and withheld a swap. The 320 × 180 clip
still lacked a readable moving-cursor cue. The four test cases took about
14–27 ms each, including image loading and calibration. All 158 focused and
4,104 full native checks passed. Scoped whitespace, analyzers and the
warnings-as-errors build passed. See `.local/sorcery-hud-grid-guide-20261122.trx`
and `.local/sorcery-hud-grid-guide-full-20261122.trx`.

Automatic reading of the in-game HUD labels and qualification of the current
Tiny UI layout, board exit and High Scores remain open. The live client still
returned its blank window, so this check sent no game input.

## HUD reference projection

Whole-frame and focused OCR of the ornamental labels missed required anchors
on the archived images. The replay reader now projects five previously
annotated label boxes from one reference into a centered capture and verifies
each against the current pixels. The existing scene classifier still requires
the correct label layout. It obtains the Close bounds from the current red X
detector, and the score comes from OCR of the current score strip.

The held-out 1280 × 720 encode read 82,174 and located Close. A separate
480 × 360 clearing frame read 83,411 and withheld Close. Covering the Score
label withheld gameplay recognition on both. These checks use PC footage and
leave the current Tiny UI player's Play, board, and exit qualification open.
All 168 focused tests and 4,130 full native tests passed with the replay
directory enabled. The receipts are `.local/sorcery-reference-hud-final-20261122.trx`
and `.local/sorcery-reference-hud-full-20261122.trx`.

The same reader can project from an independently located panel. A displaced
480 × 360 archive inside a 1280 × 720 capture read 83,411 with the supplied
panel rectangle. The full-frame projection and invalid bounds withheld the
reading. The optional instructions Play control also passed on two retained
Tiny UI captures and withheld Play when either the button or the independent
Close glyph was covered. No running visit requests the optional Play control.
Tiny UI gameplay panel location and exit remain open.
The final full suite passed 4,131 tests with both instructions and gameplay
fixtures enabled. See `.local/sorcery-play-control-full-20261122.trx`.

## Unchanged blockers outside a scoring swap

The settled outcome check now accepts a labeled blocker only in a column
outside the swapped pair and predicted clear, with that entire column still
identical across the pre-swap board and both confirming frames. The simulated
clear retained its 50 ms release-to-observation measurement with an unrelated
blocker. Moving or removing that blocker withheld credit, as did a blocker in
a cleared column. These fixtures carry explicit blocker labels. The live
reader still needs independent evidence before it can label those tiles.
All 173 focused and 4,135 full native tests passed with the archived fixtures
present. See `.local/sorcery-unrelated-blocks-20261122.trx` and
`.local/sorcery-unrelated-blocks-full-20261122.trx`.

## Bounded panel search

The replay reader can refine a panel hint at a supplied scale without being
given the exact position. It ranks nearby offsets by the Score label and
requires all five projected labels to match before deriving the score strip
and independently checking Close. In the 1280 × 720 composite, the panel
was 20 px left and 30 px above its hint. A 36 px search read 83,411 from the
clearing frame. The 12 px search and an isolated Score label both withheld
the panel. The fixture uses archived gameplay and exercises translation at a
known scale. The current Tiny UI gameplay layout still needs its own capture.
The focused replay passed, and all 4,136 full native tests passed with the
archived fixtures enabled. See `.local/sorcery-find-panel-20261122.trx` and
`.local/sorcery-find-panel-full-20261122.trx`.

## Same-level evidence

The Level label positions a separate crop for the level digit. Native OCR
did not reliably read the isolated blue digit in the archived PC frames.
The replay now isolates its blue pixels, normalizes the visible mark and
requires a unique labeled glyph match. A level-4 example from `hq2.jpg`
recognized level 4 in the widescreen encode and the separate clearing frame.
Covering the digit or making the reference ambiguous withheld the level.
Only level 4 has a labeled reference in these fixtures. The live swap gate
still requires a verified unchanged level, board settlement, and score gain.
All 176 focused and 4,138 full native tests passed with the retained footage
and instructions captures enabled. See `.local/sorcery-level-evidence-20261122.trx`
and `.local/sorcery-level-evidence-full-20261122.trx`.

## Board, score, and level from one frame

The replay now emits the scored-grid observation used by the swap verifier
from one bound image. A held-out 1280 × 720 encode supplied level 4, score
82,174, and a calibrated rising grid. The moving pair stayed labeled as
moving, and the planner withheld a swap. Mixing the HUD with a different
frame timestamp, obscuring the score, or introducing a competing level
reference each withheld the scored grid. The focused check took 124 ms
including its setup and negative cases. That is an offline test duration.
The current Tiny UI gameplay capture and live input remain unqualified.
All 4,139 full native tests passed with the retained fixtures enabled. See
`.local/sorcery-scored-board-20261122.trx` and
`.local/sorcery-scored-board-full-20261122.trx`.

## Alternate gameplay panel hints

The bootstrap reader accepts up to three candidate panel bounds. It
searches locally around each supplied position and scale, and requires
the existing five-label check. If two matches disagree about the score
or level strip, it withholds the board. Once it finds a unique board,
the caller can keep the verified region for subsequent reads.

The offline composite combined one archived 480 × 360 gameplay board
with a wider capture. The search rejected a wrong-scale hint, found the
displaced board among three hints, and read score 83,411. Inserting a
second matching board made the read ambiguous. All 149 focused checks
passed with the gameplay archive enabled. All 4,170 native checks passed
with the Sorcery Stones and REDUCED Diego fixtures enabled. Scoped
whitespace, analyzers and the warnings-as-errors build passed. See
`.local/20261122-sorcery-alternate-panel.trx` and
`.local/20261122-sorcery-alternate-panel-full.trx`. The current Tiny UI
capture and board exit still need live evidence.

## Refresh the pair before dispatch

The proposal refresh reuses the two-frame rising-board check. The newest
frame must preserve the target and visit binding, board contents, score,
level, and planned match. If it agrees, the refresh replaces the proposed
cursor center and baseline frame. A stale or repeated image, missing score,
changed level or board, excessive rise, or edited cursor position withholds
the refresh. This is an offline gate. Event dispatch still belongs to the
scheduler and requires a separate live binding.

One synthetic trace moved the pair center from `(200,97)` to `(200,94)` as
the board rose. A separate refreshed proposal verified its score gain and
expected surviving columns on two observations after the released simulated
input. Its first outcome observation came 50 ms after the receipt.
The 160 focused and all 4,181 native checks passed with the Sorcery Stones
archive enabled. Scoped whitespace, analyzers and the warnings-as-errors
build passed. See `.local/20261122-sorcery-proposal-refresh.trx` and
`.local/20261122-sorcery-proposal-refresh-full.trx`.

## Ordinary-stone cascade replay

The offline verifier computes gravity and further straight-line matches
after a planned swap on an ordinary-stone board. Each wave removes stones.
The result requires the exact final grid on two distinct captures and
keeps the existing receipt, score, level, and timing checks. A board with an
opaque blocker remains on the existing single-clear path, which requires an
unchanged blocker column outside the swap and clear. Incoming rows and
special-stone effects still need separate evidence.

The synthetic fixture predicted three clear waves. Two observations of the
settled grid verified the result with a 310 ms receipt-to-first-observation
interval. Repeated observations of either intermediate grid withheld credit,
as did an extra stone or a changed survivor. The interval belongs to the
fixture. All 173 focused and 4,219 full native tests passed with the archived
PC images enabled. Scoped whitespace, analyzers and the warnings-as-errors
build passed. See `.local/20261122-sorcery-cascade.trx` and
`.local/20261122-sorcery-cascade-full.trx`. No game input was sent.

## Installed score and tile reference candidates

The installed `ThePhantomZoneWorld-WorldData.wad` lists 100 members under
`GUI/Soblocks/`. A read-only extraction verified DDS headers for 12 selected
entries. These include ordinary and special stone art, an opening countdown,
the title, Game Over, and separate score and level textures.

| Member under `GUI/Soblocks/` | Size in pixels | SHA-256 of decoded member |
| --- | --- | --- |
| `Level.dds` | 32 × 512 | `bdac17f51e667830770b0e8955e62edf738d5b021013388ed3940db0ec6ad857` |
| `ScoreNumbers.dds` | 32 × 512 | `202bc50231fc2a3c45019eae4b6b7b7d0c521e03ce420edb5be003c5fe73f962` |
| `SoBlocks_GameOver.dds` | 256 × 256 | `83445329f613743f0308a9f263829df90bbc34f7ec65c27bb1da5a4a85d20eee` |

`Rock.dds`, `Stone.dds`, `Reinforced.dds` and `IceCube.dds` are distinct
32 × 32 references. `Frozen.dds` and `Bomb_Red.dds` are 256 × 32. These
can seed replay labels. Tiny UI gameplay capture still needs to establish
render positions, live panel identity, and an independently recognized exit.

## Replay check before the first live board capture

The existing warnings-as-errors build ran 188 Sorcery Stones and shared
Fairgrounds checks with the archived gameplay images and both Tiny UI
instructions visits enabled. The recorded instructions replay checks the
title, Play pixels and independent Close glyph. Occluding either control
withholds Play. The separate simulated named-board visit exercises Play,
active board, captured frames, High Scores close and native Idle.
See `.local/20261122-sorcery-next-visit-replay.trx`.

The current CLI exposes instructions inspection. Connecting the existing
named-board visit requires a Sorcery Stones capture choice, the retained
Play recognizer, and active-board and exit readers that can admit current
frames. The archived HUD uses panel hints and five visual anchors. The
first authorized live milestone is a short board capture and a verified
exit. Scoring swaps follow current-layout and rise-timing qualification.

## Entry and board-exit confirmation in the scheduler

The Sorcery Stones board-capture path now requires Play and Close to agree
on two fresh instructions readings from the same visit. If Play moves,
the replay withheld it, used the verified Close from the newer frame, and
restored Idle. The board recorder also waits for the active board's own
verified Close. A synthetic first board without the control delayed capture
until the next frame showed it. Both checks run under the existing scheduler
owner. The current CLI still exposes only instructions inspection.

Scoped formatting and analyzers, 189 focused checks, and all 4,258 native
checks passed with recorded Sorcery Stones and Potion Motion fixtures where
applicable. Receipts are `.local/20261122-sorcery-entry-confirmation-focused.trx`
and `.local/20261122-sorcery-entry-confirmation-full.trx`. The next production
binding needs current board and result recognition before live use.

## Bastion opening board and scoring pilot

The first `--capture-sorcery-stones` visit sent Play and reached gameplay,
but the archived title styling did not recognize the present HUD. Its
read-only post-run frame at `.local/sorcery-board-live-20261122-181030/`
supplied the 2544 × 1372 Bastion reference. The dedicated
`--recover-sorcery-stones` visit closed the observed High Scores screen and
confirmed native Idle using fresh evidence. See operation
`23b090e9e8514260ac5b4d8be52ff1e5` under
`.local/sorcery-recovery-live-20261122-181831/`.

The live board reader now distinguishes the startup Pause and countdown
from a playable board. The run at `.local/sorcery-board-live-20261122-183149/`,
operation `d531fb7cd49044938c4b1833cc4f1ed6`, observed Pause, the countdown,
and then rising stones. It read 52 frames over 5.024 seconds and saved 24.
Twelve distinct lower-board crops corroborated that the stones changed.
Maelstrom closed the board and High Scores, then a separate read verified
native Idle. No stone swap was sent during this capture.

Replay decoded score zero, level one, and legal swaps on two independent
opening layouts containing 42 and 35 readable stones, respectively.
`--sorcery-stones-one-swap` adds a bounded scoring pilot. It requires
agreeing scored reads and a fresh pair position, and checks the result against
two settled outcome frames. The first two live pilots withheld the swap.
Both exited and independently verified native Idle. The staged build
`.local/sorcery-player-build-20261122-184748/qualification.json` records
the separate rejection counts from the reader. Scoped whitespace and analyzers
and all 4,268 native tests passed with the retained captures enabled.

The cadence trace at `.local/sorcery-swap-live-20261122-184801/` admitted
152 score/level/grid reads and observed 31 distinct board crops. Most distinct
images were roughly 220–290 ms apart. The scoring pilot now waits for a
different image within 350 ms when refreshing the proposed pair. It still
requires the same level, score, move and target to agree.

The next live visit at `.local/sorcery-swap-live-20261122-185431/`, operation
`52355444a66448bc9aefa6163dcb5ab4`, accepted and released one planned swap.
The score advanced from zero to 300. The predicted clear removed three stones
in the intended column, but one survivor was still falling at the last observed
result. The short outcome window withheld full verification. Both the board
exit and independent Idle check passed. The updated outcome window continues
to require two exact settled reads and remains bounded for the one-swap pilot.

The three-second opening outcome window passed all 4,272 native tests. In
operation `97da272f4c254aa4a4124181a4f5e6ea` under
`.local/sorcery-swap-live-20261122-185916/`, the score rose from 0 to 1,225
after one released swap. Seven predicted stones cleared in one wave. The
first fully settled confirmation arrived 1,636 ms after release and a
different frame corroborated the same result. The visit exited, and an
independent check confirmed native Idle at 19:00:14 Eastern. The staged
manifest is `.local/sorcery-settled-outcome-build-20261122-185902/qualification.json`.
A second fresh visit at `.local/sorcery-swap-live-20261122-190050/`, operation
`07d2c6596f7d41acac0d2f77e2cab0e8`, verified a different opening swap from
0 to 300. The first settled read arrived 1,595 ms after release and a distinct
frame confirmed it. The independent check verified native Idle at 19:01:48
Eastern. A full level and consecutive play still need qualification.

The `--sorcery-stones-two-swaps` visit was wired through the same scheduler,
capture reader and outcome check as the opening visit. Its second proposal
must use fresh captures strictly after the first settlement confirmation.
The CLI parser, board and visit checks passed 271 focused tests. The visit
at `.local/sorcery-consecutive-live-20261122-190730/`, operation
`68b9450f5e0a472e83cb5ffbca55b620`, verified the first swap at 0 → 300.
The second search logged 94 unreadable grid phases and sent no second move.
A separate observation confirmed native Idle at 19:08:37 Eastern.

The retained `after-sorcery-stones.bmp` showed 97 blocks remaining, down
from 100 in the opening capture. Its lower rows also showed 39 ordinary
stones beyond the original search range. The revised reader uses a
second bounded phase search for the calibrated Bastion layout when the
opening search has no result. The retained replay verifies its stable
board, 300 score and level one. Its 39 ordinary stones and 59 empty cells
offered no scoring swap. The consecutive trial now allows up to 22 seconds
for a fresh row to provide another candidate after the first clear. The
replay fixture, scoped format and analyzers, and all 4,273 native checks
passed. See `.local/sorcery-late-rise-retry-full.trx` and
`.local/sorcery-late-rise-build-20261122-191444/qualification.json`.

The revised live visit at `.local/sorcery-late-rise-live-20261122-191456/`,
operation `c8db9555241941e388f4d8678f0fef93`, released two different swaps
on one board. The first was verified at 0 → 300. After the second, the
score reached 600 and the final recorded read showed the intended
three-stone clear at 1,408 ms after release. Only one recorded read had
all cells known at that point. The second move did not meet the independent
settled-frame requirement. Native Idle was independently verified at
19:15:48 Eastern. The next test needs reliable settlement confirmation
after the second clear, then direct reads of the level's blocks remaining.

The next live stage allows up to 350 ms between the two distinct settled
frames. This matches the measured display cadence used by the proposal
refresh. The per-action receipt window, same score and level, bounded
rise, and exact predicted board still apply. The default replay window
stays at 200 ms. Offline checks admitted a qualifying 250 ms interval
and withheld a 351 ms interval. All 4,275 native tests passed with the
late-rise fixture enabled, along with scoped format and analyzers. See
`.local/sorcery-live-confirmation-cadence-full.trx` and
`.local/sorcery-settlement-cadence-build-20261122-192445/qualification.json`.

The fresh visit at `.local/sorcery-settlement-cadence-live-20261122-193420/`,
operation `d467b4bdbc12452a9f1fffb85b6275a5`, passed both consecutive swaps.
The score rose from 0 to 300 and then to 600. The first settled reads arrived
at 1,286 and 1,246 ms after release, each confirmed by a distinct frame 50 ms
later. These confirmations fit the old timing limit too. Native Idle was
independently verified at 19:35:47 Eastern. The retained game frames show
the level target changing from 100 to 94 blocks remaining.

The calibrated Info strip now reads the `Blocks remaining` label and count.
The retained opening and two-swap frames independently replayed 100 and 94.
Covering the strip withheld the count. The CLI accepts `--sorcery-stones-swaps`
with a scoring target from 1 through 36. The longer trial records a fresh
counter observation after each verified settlement when the same level is
still readable. A missing count stays unknown, and a released swap without
two settled reads still stops the sequence. This option measures consecutive
scoring progress and does not claim a full level or natural results.
All 4,278 native tests and scoped checks passed. See
`.local/choo-sorcery-objectives-full.trx` and
`.local/sorcery-objective-count-build-20261122-194337/qualification.json`.

The longer visit at `.local/sorcery-objective-count-live-20261122-194351/`,
operation `9ec53fd0d04b479ba246facd3a5fafa0`, verified two swaps from 0 to
900 to 1,200. It read 94 then 91 blocks remaining. The third released swap
raised the score to 1,500. The final board showed the predicted survivors
one row up and seven new bottom stones. The board origin had wrapped from
402.65 px to 434.76 px as the row entered. The existing no-row verifier
withheld that clear, and the attempt exited 2 before a fourth swap.
The separate recheck verified native Idle at 19:44:56 Eastern.

The row-arrival replay accepts one measured vertical wrap only when the
entire predicted survivor board agrees after shifting up one row and the
new bottom row is fully observed. It withholds a partial row, an altered
survivor, a new row without the measured wrap, and uncalibrated replay.
All 4,283 native tests passed. See `.local/sorcery-incoming-row-full.trx`.

The first fresh attempt with that change scored 300 after a released
opening swap. Its fully read board matched the predicted three-stone clear,
but the receipt timestamp was 303 ms after the proposal frame. The outcome
check was comparing frame freshness at mouse release, although the dispatcher
checks freshness when admitting the bounded click. That blocked verification
by 3 ms. No second swap was sent. Native Idle was independently verified at
19:49:42 Eastern. See `.local/sorcery-incoming-row-live-20261122-194850/`,
operation `020e99124f04406fa64bd1fa36320c9f`.

The verifier now checks freshness against the dispatcher admission stamp
and separately bounds admission-to-release and release-to-settlement.
Tests accept the same board evidence when admission is fresh and reject
stale, pre-capture, post-release and overlong admission sequences. The
existing release-only replay behavior remains the default when no admission
stamp was recorded. All 4,288 native tests, scoped formatting and analyzers
passed. The staged build is
`.local/sorcery-action-clocks-build-20261122-195428/qualification.json`.

The next holdout verified seven consecutive released swaps, scoring 0 → 2,100
and reading 79 blocks remaining. Each admission used a 24–35 ms old board
and release arrived 249–273 ms later. The eighth click was released, but the
scored-board reader did not verify its outcome. The saved exit frame visibly
shows 2,700 and 73 blocks remaining. Those figures are screen measurements
separate from the failed receipt. A separate observation verified native Idle
at 19:56:14 Eastern. See `.local/sorcery-action-clocks-live-20261122-195441/`,
operation `e82e73d522234ef6a5b5a83d2a5bc498`.

The live score crop clipped leftmost digit ink in the retained 2,700 frame.
The updated crop preserves the leading zero while avoiding the panel border.
When the narrow OCR pass is unreadable, the current layout can retry at a
larger scale with the same eight-digit contract. The retained 0, 600 and
2,700 board images replayed their scores and counters. All 123 focused and
4,289 full native tests passed. See
`.local/sorcery-eight-swap-score-crop-focused.trx`,
`.local/sorcery-eight-swap-score-crop-full.trx` and
`.local/sorcery-score-crop-build-20261122-200201/qualification.json`.

The next fresh visit verified four swaps to 1,500 and 85 blocks remaining.
The score also rose from 600 to 900 between two actions. The fifth released
swap scored 2,400, but the last in-window board still had unreadable cells.
The later exit capture at 3,669 ms after release showed 2,400 and 79 blocks
remaining. No sixth move was sent. Native Idle was independently verified
at 20:03:39 Eastern. See `.local/sorcery-score-crop-live-20261122-200215/`,
operation `30ace1cff8b94b3eaab428ca6a466d2f`.

The trial now watches for settlement for up to five seconds only if a
score increase was read within the initial three seconds. It does not
send another swap while that outcome is unresolved. The report also keeps
a bounded tail of the latest scored observations so a long visit retains
its ending phase and recognition state. Replay accepted matching settled
frames after 3,700 ms and rejected a confirmation outside five seconds.
All 4,291 native checks passed. See `.local/sorcery-delayed-cascade-full.trx`
and `.local/sorcery-delayed-cascade-build-20261122-200740/qualification.json`.

The next holdout verified three swaps to 900 points and 91 blocks remaining.
During the fourth search the board continued rising and the reader saw
1,200 points without a fourth input. The search did not acquire two fresh
agreeing reads of a legal pair before its deadline. The exit frame has a
fully readable board with an immediate scoring move, so the evidence does
not establish a planner dead end. Reproduce that board and check the timing
of the fresh-read pair after an unsolicited board change. The visit exited 2
and independently verified native Idle at 20:09:21 Eastern. See
`.local/sorcery-delayed-cascade-live-20261122-200753/`, operation
`eee2a66e0ae641cba5031eef567886d1`.

The pinned exit image replayed at 1,200 points and 88 blocks remaining.
Its fully read board planned a swap at row 13, left column 5 using
zero-based indices. A synthetic pair 250 ms apart replayed that board
through the calibrated live gate. The standard 200 ms replay gate
withheld it. A matching later score can extend the live search to let
the new board settle, up to five seconds beyond the original deadline.
Disagreeing or stale score reads do not extend it. The wider timing
still requires a separately refreshed identical proposed pair before
input. Scoped format, analyzers and all 4,293 native tests passed.
The next live build is `.local/sorcery-fresh-pair-build-20261122-202309/qualification.json`.

The 20:33 Eastern visit started from a verified awake Bastion sigil after
the foreground target, prompt, absence of dialogue and menus, and desktop
quiet period agreed. Four released swaps verified a score of 1,800 and
85 blocks remaining. The fifth clear reached 82 blocks. Its receipt read
2,700 twice, but subsequent reads and the saved exit frame show 2,100 at
the same block count. The fifth score has conflicting evidence and remains
unqualified. The sixth search sent no input, and a separate frame and
UI-tree read confirmed native Idle at 20:34:49 Eastern. See
`.local/sorcery-fresh-pair-live-20261122-203321/`, operation
`b83b34d03ab64b199bb26a32a85b35c7`.

The calibrated reader now checks the top stroke of each digit reported as
one or seven. The retained 2,100 and 2,700 images pass their own pixel
check and reject the other score. Uncertain strokes leave the score
unknown. A board read below the last confirmed score also withholds the
next proposal while fresh frames are pending. Scoped formatting, analyzers,
and all 4,294 native tests passed with both frames enabled. The next live
build is `.local/sorcery-score-stroke-build-20261122-203926/qualification.json`.

## Two and four score strokes

At 21:40 Eastern, the fresh holdout verified its first three swaps through
900 points. The fourth clear was logged as 1,400, but the exit frame shows
1,200 and 88 blocks remaining. The reader refused 568 lower-score samples
after the incorrect confirmation and sent no fifth swap. The scheduler
exited 2 for the unfinished 12-swap visit. An independent observation
confirmed native Idle at 21:41:52 Eastern.

See `.local/sorcery-score-stroke-live-20261122-214035/`, operation
`f13b2c4ed37a4bf8a534a759f9f614fd`. The retained score crop shows the
upper curve of two. The earlier 2,400 holdout shows the narrow top
and long middle crossbar of four. The native check requires the
corresponding stroke pattern before accepting an OCR read. Both frames
accept their observed values and withhold the competing readings of
1,400 and 2,200. The 2,100 and 2,700 replay cases still pass. All 130
focused tests and all 4,333 native tests passed. Scoped formatting and
analyzers passed. The next live build is
`.local/sorcery-two-four-build-20261122-214653/qualification.json`.
The updated recognizer still needs a fresh live board.

## Board-first score recovery

The 1,200-point exit image now replays with the score strip covered.
The board and level remain readable. The decision replay uses that recorded
layout with simulated fresh observations to verify a proposal refresh across
the original 1,400 to 1,200 disagreement and when the new score is absent.
The exact survivor gate accepts an owned, released swap with two fresh
agreeing clears even if the score is missing or disagrees. It still
withholds unchanged boards and unreleased inputs. Reports retain separate
board-verified and score-verified counts.

When no active gameplay HUD is readable, a sampled result check can hand
the operation back to the shared Fairgrounds verifier. It then verifies
the panel before using its control. The optional host log candidate is
recorded separately from the visual outcome.

