# Dueling Diego saved HUD and cadence

The retained Maelstrom recording `20261031-005205-b0cd00cf` contains the
local 1282 × 752 instructions, stage one, the transition into stage two,
and High Scores. This is a record of the October 31 client and layout.
The visual review used the saved contact sheet under
`.local/diego-observer/current-20261031-contact.png`.

Native Windows OCR uses the localized game title plus Health and Score
labels to find the gameplay HUD. Frame 6 read 0 and frame 9 read 5. Frames
61 and 62 still read 201 while their playfield was dark. Frame 63 had the
same score and sufficient playfield visibility. The instructions and High
Scores frames did not match the gameplay HUD. Low visibility withholds an
arena reading. It does not identify the cause or grant a gameplay action.

The saved capture contains 116 samples over 126.640 seconds, or 0.9081
samples per second by frame intervals. Gaps ranged from 1,000.141 ms to
1,290.325 ms, with a 1,025.236 ms median and a 1,253.757 ms nearest-rank
95th percentile. Four adjacent pairs had identical image digests. The
two user-labeled samples for a close bat and the bat's disappearance were
1,022.803 ms apart. The two dark frames to the first readable stage-two
sample spanned 2,013.166 ms from frame 61 to frame 63.

These are sampling intervals. There are no synchronized input events in
this recording, so cue-to-input and release-to-outcome fields remain empty.
This footage supports scene and score replay. A higher-cadence recording
with input timestamps is needed to measure reaction time.

The digest-bound report is
`.local/diego-observer/saved-20261031-cadence-20261121.json`. The source
manifest SHA-256 is
`bbda4d866522d10bc1572f9bf995e78d83ed8a9b2e20f49628f1e09641d75f22`.
Eight source image hashes and their dimensions were checked against the
manifest. Set `MAELSTROM_DIEGO_HUD_REPLAY` to the source recording folder
to run the native fixture. All 12 focused and 3,595 full native tests
passed. Scoped formatting and analyzers passed. No live capture or input
occurred.

## Instructions, playable board, and High Scores

The native panel reader uses focused reads on the same 1282 × 752 archive.
The main menu needs both the title and the Controls and Basic Rules labels.
The Play control also needs its own button artwork. High Scores uses the
centered heading and the title. The shaded red X is checked independently
in each recognized panel, using the menu title or gameplay HUD as its
position anchor.

The readable gameplay HUD exposes closure for the capture visit. The dark
stage-transition frames remain unknown and supply no control. High Scores
supplies closure only. Covering either instruction button with an opaque
patch withheld that control.

The shared fairgrounds scheduler now accepts a Dueling Diego capture
profile in replay. Synthetic checks exercise Play, capture, board exit,
High Scores dismissal and observed native Idle. The scheduler withholds
Play when the instruction exit is unverified. The profile has no live
command or input binding. Current layout, exit behavior and reaction timing
still need an authorized capture.

All 62 focused and 3,617 full native tests passed. Scoped formatting and
analyzers passed. The visual evidence is retained in
`.local/diego-observer/saved-panels-20261121.png`.

## Rewards before High Scores

The same archive shows 263 on the last sampled board, then the Rewards
animation. Continue was already visible on the first Rewards frame,
before the score appeared. The first Rewards frame and the first frame
showing 263 on Rewards are 3,278.882 ms apart. High Scores first appears
1,001.929 ms after that. These are sample intervals. The recording has
no synchronized button input, balance check or native Idle evidence.

The native reader now accepts a Rewards observation only in a caller's
Diego Rewards context. It withholds Continue while the score strip is
unreadable, and it still requires the existing independent button
appearance check once the score becomes readable. The local evidence at
`.local/diego-observer/saved-rewards-20261121.json` verifies the digests and
original timestamps of six archived images.

The first OCR crops missed the small yellow score and the hovered white
Continue label. The calibrated score crop uses a yellow-ink mask and white
padding. The button label uses a separate padded color crop at native
scale. In the archived test, covering the button withheld Continue while
preserving the score observation. The reader still needs a capture-only
transport binding and a current-client layout check.

All 67 focused and 3,695 full native tests passed with the archive enabled.
Scoped whitespace and analyzer checks passed. The receipts are
`.local/diego-rewards-focused-final.trx` and `.local/diego-rewards-full.trx`.
Crop diagnostics are saved in `.local/diego-rewards-crop-diagnostics.trx`.

## Capture-only scheduler binding

The explicit `fairgrounds-visit --capture-dueling-diego` option uses the same
target identity, one input lease, countdown and cleanup as the other
fairgrounds visits. Diego selection requires two agreeing selector frames
with the close control. Play requires fresh instructions with both
verified controls. The recorder waits through obscured frames for a
readable board and then uses the shared five-second burst. The window-only
PNG writer targets 12 samples per second and caps output at 64 images. The
burst report and image timestamps are written under `dueling-diego-board`.

The visit attributes the generic Rewards screen to Diego after its own
verified Play or Board close. A resume clears that attribution. The
scheduler replay passes a pending Rewards frame, verifies Continue on a
frame with the final score, dismisses High Scores and verifies native Idle
under the same lease. The replay uses fake transport receipts. Current
panel geometry, delivered capture cadence and gameplay reaction timing
still need current-client evidence.

All 160 focused and 3,698 full native tests passed with the Diego,
Sorcery Stones and Potion Motion recordings enabled. Scoped formatting
and analyzers passed. The built CLI advertised the new flag in an offline
help report. Receipts are `.local/diego-capture-transport-focused.trx`,
`.local/diego-capture-transport-full.trx` and
`.local/diego-capture-transport-help.json`.

## Fragmented reward score reads

The reward reader now joins numeric OCR fragments in left-to-right order
when their bounds fit one row of the calibrated score strip. The join
allows gaps up to half the height of the shorter adjacent token. A second
row, overlap, larger gap, text, or out-of-strip token withholds the score.
The independent Continue check still applies. The `26` + `3` split is
synthetic test evidence. The archived reward sequence supplies the real
263 score and earlier frames with the score pending.

The warnings-as-errors build and scoped whitespace and analyzer checks
passed. The restricted test runner could not connect to its test host.
In the interactive Windows session, all 91 focused tests passed with the
saved Diego recording enabled. The first full run passed 3,932 of 3,933
tests. The scheduler cancellation check failed its one-second callback
assertion, then passed on its own. The full rerun passed all 3,933 tests.
Receipts are
`.local/diego-reward-score-row-interactive-focused.trx`,
`.local/diego-reward-score-row-full.trx`,
`.local/diego-reward-score-row-scheduler-retry.trx` and
`.local/diego-reward-score-row-full-retry.trx`.

## Shared HUD and Rewards score row

The gameplay HUD and Rewards use the same adjacent-digit parser with their
own score regions. In the HUD the first fragment must start near the SCORE
label. The existing single `O` interpretation remains restricted to the
HUD and applies only to a lone score token. Synthetic cases cover an
ordinary split score, a second baseline, a large gap and mixed letters and
digits. The HUD read still reports playfield visibility separately.

The saved 1282 × 752 replay reads 263 both on gameplay frame 108 and on
Rewards frame 112. Earlier Rewards frames still withhold Continue while
the score is unavailable. The source samples are 4.28 seconds apart and
give no input-to-outcome measurement.

All 39 focused and 3,964 full native tests passed with the archive
enabled. The warnings-as-errors build and scoped formatting and analyzer
checks passed. Receipts are `.local/diego-shared-score-row-focused.trx`
and `.local/diego-shared-score-row-full.trx`.

## November 22 live visit

The initial visit sent zero inputs because the sigil image expired between
recognition and dispatch. The retry prioritized recognition of the outside
prompt. The shared visit can request one fresh prompt when no dispatch was
attempted. The expiry and rejected-dispatch cases both passed offline.

The second live visit verified the selector, instructions, and visible
gameplay board before and after the five-second recording window. Five
transport receipts were accepted with release confirmed, covering entry,
Play and both close controls. A separate native Idle verification passed. The
burst itself admitted zero frames and saved zero images. The two board
snapshots came from the shared frame reader. The burst still opens its own
capture session. Its source timestamps and rejection counts need a check
before another gameplay recording claim.

See `.local/diego-live-retry-20261122-001919/visit.json` and
`.local/fairgrounds-live-progress-verified-20261122.trx`. This run qualifies
selector-to-board entry and exit on the tested setup. Capture cadence and
gameplay response remain open.

## November 22 shared-source capture

The burst now subscribes to Maelstrom's shared capture source, using REDUCED
for Diego and REAL for Conjuration recognition. The PNG writer still saves
at most 12 frames per second. The report now records candidates, timestamp
rejections, source readback drops, subscriber drops and readback errors.
All 223 focused tests passed, including the first fresh frame boundary and
saved Diego replays. Format, analyzer and warnings-as-errors checks passed.

At 12:28:33 a.m. Eastern the capture-only visit completed on the 2544 × 1372
Tiny UI window. It admitted 169 frames and saved 54 PNGs over the five-second
burst. The source rate at the subscriber was 34.1 fps. Its 95th-percentile
frame gap was 38.9 ms and capture-to-pixels latency was 58.8 ms. All admitted
timestamps were distinct. There were 120 skipped readbacks and zero
subscriber drops, timestamp rejections or readback errors. A saved frame
showed the playing field, Diego, an approaching barrel and the HUD. The
five menu actions released, and both finalizer Idle checks passed. Gameplay
controls and reaction timing remain unqualified. The 60 fps target remains open.

See `.local/diego-shared-burst-20261122-002744/visit.json`, `cadence.json`,
and `.local/fairgrounds-shared-burst-20261122.trx`.

The 54 PNGs have distinct byte hashes and strictly increasing source
timestamps. They are 1280 × 690. The historical 648 × 400 tutorial pack
declined the first image at its exact-size check, so the capture does not
qualify the old templates. A current-layout pack needs its own examples
and separately held-out frames. The complete native suite passed all
4,100 checks in `.local/fairgrounds-shared-burst-full-20261122.trx`.

## November 22 REDUCED HUD replay

The native HUD reader replayed four digest-pinned PNGs from the current
1280 × 690 REDUCED capture. All four resolved the playfield around Diego and
read the visible score of 0. Masking the interior in one copy preserved the
score read and withheld playfield readability. The replay uses each PNG's
original capture time from `dueling-diego-board-frames.json`.

The 54 saved images cover 4,861.25 ms from first to last image, or 10.90 fps
by intervals. The image gap was 105.61 ms at the 95th percentile and
116.66 ms at maximum. The 34.1 fps measurement above is from the capture
subscriber. These PNGs can locate coarse cues for annotation. The capture
contains no gameplay input or synchronized action outcomes for timing a
reaction, and the historical sprite templates still need replacement.

Set `MAELSTROM_DIEGO_REDUCED_REPLAY` to the local `dueling-diego-board`
folder named by the shared capture visit receipt to enable the four cases.
The focused runner reported 21 passes, with those four images enabled and
the optional October 31 archive unset. Scoped whitespace, analyzers and
the warnings-as-errors test build passed. See
`.local/20261122-diego-reduced-hud-final.trx`.

## November 22 independent barrel grouping

The capture visit and separate native Idle reading both completed with exit
0. The capture subscriber admitted 168 frames at 33.81 fps with a 33.36 ms
95th-percentile gap. The 56 saved PNGs averaged 11.17 fps with a 105.55 ms
95th-percentile gap. The unchanged pack recognized Diego in all 56 saved
images. The new grouping rule found two separate approaching groups in
frames 54 and 55. Frame 55 separated the first pair from the third barrel
by 119 REDUCED pixels. No gameplay controls were dispatched.

The receipt, independent Idle check, original frame manifest and replay
are in `.local/diego-teacher-cue-live-20261122-205015/`.
This opening supplies a visual cue for teaching staggered jumps. It cannot
measure jump input, landing, or the pause between groups.

## November 22 guided demonstration

Maelstrom opened Diego from the Bastion sigil, verified the playable board,
and released all three entry actions before the player took over. The
one-minute teaching recording retained 3,530 unique frames at 57.48 fps.
The encoder verified one-to-one timestamps and rejected zero queued frames.
The 95th-percentile source interval was 22.22 ms. A single 1,389 ms gap
followed the first source frame. The recording ended during play at
187 visible points and three hearts.

The clip shows the player clear one barrel and then a separate pair without
losing a heart. The Space presses occurred at 20,801.87 and 22,080.89 ms.
Right was released for 448.04 ms between them. Both presses fell inside
16.67 ms source intervals, and the video shows Diego grounded before the
second jump. This is one demonstrated sequence for replay. The timing remains
dependent on spacing and should be checked on fresh runs.

The start and recording reports, synchronized source timestamps, observed
controls, and sampled frame sheet are under
`.local/diego-guided-20261122-210618/`. The offline start/finish contracts
and CLI checks passed 168 tests in
`.local/diego-guided-checks/diego-guided-focused.trx`.
The session's `reviewed-diego-session.json` copy contains one timeline
annotation for the successful sequence. The original session is preserved.

The post-recording read-only probe returned an observation error. It reported
cleanup complete and zero inputs. The player then reported manually restoring
native Idle. Automatic guided closure still needs live verification.

## November 22 result-driven guided demonstration

Maelstrom opened Diego and released the entry actions. The recorder retained
16,129 distinct frames across 275.10 seconds, measured 58.63 source fps,
and verified one-to-one video timestamps with zero encoder queue rejections.
The 95th-percentile frame interval was 22.22 ms. The captured Rewards screen
visibly shows a final score of 177. The reader missed it and recognized High
Scores after the player's Continue click at 273.77 seconds. The original
controller waited on media verification, and the player restored Idle
manually. Finish was cancelled before the foreground gate admitted input.

The saved session and receipts are under
`.local/diego-guided-result-20261122-211727/`. The native Rewards
frame at 265 seconds reproduces the score read failure in
`.local/diego-guided-checks/diego-native-rewards-before.trx`.
The annotated crop in `result-regions.png` shows why the old score and
Continue regions lose parts of both labels at 2544 × 1372.

The repaired reader retains the archived text bands and adds the native
score and button crops, plus an alternate contrast for the Rewards title.
The search then covers grid sectors 2 and 5 while preserving title
alignment and button artwork checks. The native replay recognizes 177
and Continue in sector 2. A synthetic copy shifts only the button artwork
into sector 5 and verifies the new click bounds. The original frame with
the search grid is previewed in `continue-sectors-preview.png`.
All 221 focused checks passed in
`.local/diego-guided-checks/diego-sector-clean.trx`. Scoped formatting,
analyzers, and the warnings-as-errors test build passed.

The guided recorder now publishes a result and capture-release receipt
before independent video verification. The closing action still requires
a fresh result read and follows the existing input lease and Idle checks.
The corrected end-to-end cleanup timing remains untested live.

## Shared result reader and numeric OCR recovery

Two Rewards images extracted one second apart from the 177-point run
verify the guided finish trigger with numeric OCR disabled. The rendered
score ink establishes that the Rewards animation has presented the final
row. Continue still needs matching text and button artwork on fresh
frames. The archived blank, mana, and gold award frames stay unready while
that row has no score glyphs.

The installed `MinigameInterface.lua` postgame function emits a log message
with the game name and score. During recording or an owned visit Maelstrom
can read that exact event from new `WizardClient.log` bytes. It opens the
selected client's log read-only and records only the sanitized result
candidate. The saved videos carry no host log stream. Parser tests use
synthetic events, and live availability and process attribution remain unqualified. A host
candidate cannot supply a control or verify a reward.
