# Shared capture in Observe, Gameplay Sampler, and Timeline

Observe now owns one selected-window capture. The preview borrows REDUCED.
Existing recognizers, Dodge advice, and the Find pointer use the paired REAL
view where they need original pixels. The Sampler saves REAL stills with
source timestamps and retains its original recording limits and independent
manual-label check.

Timeline borrows the workspace's source when Observe is connected. A Timeline
opened without Observe creates one source of its own. Each video chunk borrows
the raw frames from that source. Closing a chunk releases its video writer,
leaving Observe connected to the same frame session. Workspace video recording
uses that same writer path, including when the preview is paused intentionally.

The optional **Share visible text (OCR)** box in Timeline starts the existing
shared OCR reader once for the session. It samples at 2 Hz, tries REDUCED first,
and reuses the same REAL frame for an empty-result retry. Local readers can use
`capture-ocr.json` during the recording. `capture-ocr-summary.json` reports
samples and errors separately from the video and existing telemetry track.

The selected process and geometry checks still gate capture. The existing
clock, file size and input-recording limits still gate stills and Timeline.
The selected-window feed supplies pictures. Existing game operations and
policies determine whether an action is permitted.

## Offline replay

The Albino Lasher and Rentenius fixtures exercise the shared source with
six decoded frames at their recorded monotonic timestamps. Preview receives
1280 × 690, the re-opened stills retain 2544 × 1372, and Timeline's raw-writer
test receives the same source timestamps. The test separates one readback per
shared frame from video receipt. A second writer is rejected while a chunk
is active. The next chunk attaches to the same publisher while Observe stays
connected. A separate test verifies a source fault stops delivery and reaches
the video writer.

Replay tests exercise the shared source and recording contracts. WinForms
preview cadence and Windows encoder performance remain live measurements.

The scoped formatting and analyzer checks and the warnings-as-errors build
passed. The focused suite passed 252 tests in
`.local/workspace-capture-recheck.trx`. The full suite passed 3,865 tests in
`.local/workspace-capture-full.trx`.

## Wizard101 session upkeep

On November 21 the existing `idle-cycle --cycle-mode round-trip` command
recognized native Idle and the Mini Game Sigil at 2544 × 1372. The wake key
was sent and released. The next frame did not arrive and the command exited 2.
The restricted lookup could not see the desktop session. A check in the
Windows session found the original Wizard101 process and window responsive.
Return to Idle was unverified by this run. It exercised the existing Idle
command independently of the new workspace capture wiring.

The command and operation receipts are in
`.local/w101-bastion-keep-fresh-fef8228e/idle.json` and
`.local/w101-bastion-keep-fresh-fef8228e/data/operations/64b7e6c537cc4de28303ccbffa91113c/idle-cycle.json`.
The existing 20-minute check-in now tries a qualified cycle on each eligible
check-in, with a five-minute allowance for activity already verified.
The scheduler's focus, user takeover and readiness checks still apply.

## Idle was visible after a focus interruption

At 10:11 p.m. Eastern on November 21, the source build woke Wizard101
from native Idle, verified the Options menu and released one Idle click.
Focus changed during the post-click observation. The command returned
exit 2 without its same-owner final recheck. The saved post-click frame
shows **YOU ARE IDLE**, and its independent UI-tree result shows stable
Idle with confirmed restoration and disconnect. No input followed the
interruption.

The operation report is under
`.local/w101-upkeep-20261121-focus-restored-220959/idle-cycle.json`.
`focus-interruption-review.json` in the same directory identifies the
original tree, frame hash and released actions. The review confirms the
state at capture. The scheduler's result remains interrupted by focus.

The source now retains matching post-click evidence in the Idle report
when a final readiness check interrupts the run. Both the visual and UI
readings must identify Idle after the accepted and released click. The
diagnostic cannot grant input or substitute for the same-owner recheck.

All 103 focused and 4,031 full native tests passed. Regression cases
cover focus loss after a saved frame, agreement and disagreement on Idle,
and no additional input on readiness loss. Scoped formatting, analyzers
and the warnings-as-errors build passed. The receipts are
`.local/idle-focus-and-skull-final-focused.trx` and
`.local/idle-focus-and-skull-final-full.trx`. Live verification of the
updated diagnostic remains pending.

## Wait for focus before completing the Idle recheck

The round-trip now uses the persistent focus wait. An observation interrupted
by a readiness change can wait through loss of foreground under the same
control owner. The active deadline pauses during that wait and the resume
countdown. Once focus is stable, the operation reads the UI tree and game
frame again. A fresh, matching Idle observation after the released click
advances the original cycle. The independent recheck then confirms completion.

The recheck also waits when focus disappears after the main cycle has read
Idle. A resumed read that confirms Idle needs no additional input.
Cancellation, target change, takeover and uncertain release still prevent
resumption. The saved post-click diagnostic remains available when the run
cannot resume. The previous live interruption is preserved as recorded.

All 89 focused and 4,035 full native tests passed. The regression waits
with two input releases already recorded, then completes using fresh Idle
evidence. It also stops cleanly when cancelled while waiting. Scoped
whitespace, analyzers and the warnings-as-errors build passed. The receipts
are `.local/idle-focus-wait-focused.trx` and `.local/idle-focus-wait-full.trx`.

### Live round trip with stable focus

At 10:30 p.m. Eastern on November 21, a live round trip completed and the
CLI exited 0. The cycle sent two accepted, released inputs. The wake key
opened Options, then one Idle click returned Wizard101 to native Idle.
The post-click frame and UI tree agreed on native Idle. The independent
recheck used a newer frame and UI-tree reading, confirmed native Idle
again, and sent zero inputs. Hook restoration and disconnect were confirmed
for both readings. Foreground stayed stable throughout this visit. Live
loss and reacquisition remain unverified.

The wrapper is `.local/w101-upkeep-focus-wait-20261121-222952/idle-cycle.json`.
Its artifact list points to the main `idle-cycle.json` and the independent
`idle-recheck/idle-cycle.json` under operation `6266bf74cc5441818b107cdcc95bbd8c`.
# Optional OCR sector profiles

Timeline offers screen-area profiles when **Share visible text (OCR)** is
enabled. The default covers the whole window. Each profile uses the same
numbered 3×3 grid in the actual REAL or REDUCED view.

| Profile | Sectors |
| --- | --- |
| Navigation | 2, 4, 5, 6, 8 |
| Minigames | 2, 5, 8 |
| Menus and travel | 2, 5, 8, 9 |
| Health, mana, energy and potions | 7 |
| Quest tracking, interaction and XP | 8 |
| Social quick-port and Team Up | 3 |

The capture source still produces one window frame. OCR borrows only the
selected crops, joins adjacent sectors when they form a rectangle, and
maps recognized boxes back into that view's coordinates. The OCR receipt
retains the selected sectors, view dimensions and original frame stamp.
Whole-window recording and gameplay subscribers retain their normal capture.
The profiles are starting regions for recognition. They grant no authority
to interact with menus, players or Team Up.
