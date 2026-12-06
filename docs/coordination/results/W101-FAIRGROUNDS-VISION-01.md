# Fairgrounds sigil recognition replay

November 20, 2026. The shared Wizard101 screen reader now recognizes the fairgrounds sigil from its lower-screen title and a separate, aligned `Press … to Play` row. Both cues must be in the same prompt area. The recognizer preserves `NativeIdle` when the Idle banner is visible. It reports `wizard101.fairgrounds.prompt-visible` with an empty control list.

The retained Bastion frame shows `MINI GAME SIGIL`. Windows OCR read `MINI GAN SIGIL` at its recorded 2544 × 1372 window dimensions. The reader accepts that one alternate transcription only for the full localized title with the separate play row. An exploratory cropped OCR retry still misread the title and was removed. The saved-frame test uses the full-size decoded PNG, SHA-256 `052776a5684501f3402e50bd9f57796dd71a9cb1e03738eef71f4d135800ecc8`, extracted at the 0.5 s seek from the [original capture](W101-BASTION-OBSERVE-01.md). A reduced review image was insufficient for qualifying the Idle read. Synthetic 720p and 1440p text fixtures additionally check a competing title, a title-only frame, and a generic play prompt.

## Verification

- Set `MAELSTROM_FAIRGROUNDS_REPLAY_FRAME` to the full path of `.local/bastion-observe-4c42046f/verification-native.png` and ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101MenuRecognitionTests|FullyQualifiedName~PetDancePostGameTests|FullyQualifiedName~ModuleRecognitionTests'`. Exit 0, 59 tests passed. Receipt `.local/bastion-observe-4c42046f/fairgrounds-vision-verified.trx`.
- Scoped whitespace format, whitespace verification, and analyzer verification exited 0.

This run used saved pixels and synthetic tests. No live input, window capture, focus change, or installation occurred. The existing one-shot combat sigil command uses client UI-tree evidence and has no fairgrounds selector verification or Idle cleanup. Next, connect this visual cue to a bounded selector visit through the shared scheduler, verify the selector independently after X, and verify cleanup before collecting Conjuration board states. Different live UI scales and independent clips remain unqualified.

## November 22 focused Idle and sigil read

Two fresh 2544 × 1372 captures visibly showed `YOU ARE IDLE` and `MINI GAME SIGIL`, but the whole-frame OCR returned only a generic outside prompt. No input was sent. When an agreeing UI-tree read identifies the Idle sigil with loading, dialogue and menus clear, the observer now reads the focused banner and prompt strips on the same captured image. Both independent visual cues are still required. The two retained images passed. Covering either cue withheld the focused result. The warnings-as-errors build, formatting, analyzers and 203 focused tests passed in `.local/fairgrounds-idle-sigil-focus-verified-20261122.trx`.

The current-client recognition check also confirmed both cues. The following wake was accepted and released. The tree then reported Options open and native Idle false. All later capture images in the primary and same-owner recheck had the pre-wake SHA-256, despite advancing timestamps. A one-window diagnostic through Windows rendering also returned the Idle view. No Options control or second command was authorized. The final receipt leaves native Idle unverified. See `.local/w101-idle-sigil-cycle-20261122-005021/idle-cycle.json` and `window-render-diagnostic.png`. The last verified completed interaction and Idle were at 12:28:33 a.m. Eastern in the Dueling Diego visit.

A later clean probe captured a white view at 12:55 a.m. while the tree still reported Options. No further input was sent. See `.local/w101-idle-recovery-probe-20261122-005513/observe.json`. All 4,102 full native tests passed in `.local/fairgrounds-idle-sigil-focus-full-20261122.trx`.

## November 22 blank viewport follow-up

The 1:05 a.m. receipt compares byte-for-byte with the earlier white window. The source reader now samples the window interior before spending time on OCR. A uniformly near-white sample produces the diagnostic `blank-white-client-frame`, leaving its scene Unknown and reporting no controls or visual facts. Varying one sampled interior point returns the image to ordinary recognition. The diagnostic does not identify the cause or infer that the client exited.

The tests replay the actual blank frame and a synthetic window with a title bar. All 274 focused and 4,104 full native checks passed with the saved Sorcery Stones gameplay and instructions enabled. A separate 1:09 a.m. observation verified the diagnostic on the same live window with zero inputs and clean hook teardown. See `.local/fairgrounds-blank-frame-20261122.trx`, `.local/fairgrounds-blank-frame-full-20261122.trx` and `.local/w101-upkeep-recovery-watch-20261122-010523/diagnostic-recheck/observe.json`.

## November 23 small-window Conjuration admission

The 2:18 p.m. Eastern preflight agreed on native Idle and the Mini Game
Sigil. The post-countdown 1282 × 759 frame still showed both cues, but the
visual reader saw only Idle. The visit exited 2 before any input and had no
Idle recovery obligation. The preflight and visit are in
`.local/w101-fairgrounds-checkin-1418/`, operation
`d7a0799498ba4df6901bf5b7b33e7544`.

On the retained frame, the original prompt-strip reader saw the Play row
and only the last word of the title. A tighter high-contrast crop recovered
the title suffix. The first word is now recovered from the recorded glyph
shape at this exact capture size. The visual classifier still checks the
full aligned title and the separate Press / To Play row. A replay with the
first word covered keeps the prompt unverified, and the previous larger
layout still passes. Scoped formatting and analyzers passed along with 156
focused tests and all 4,540 native tests. See `narrow-sigil-before.trx`,
`narrow-sigil-regression.trx` and `narrow-sigil-full.trx` in the same local
folder. The source repair has yet to be tested live.

## November 23 borderless Conjuration admission

The 5:48 p.m. Eastern check selected the foreground game window by its
title and process start time. The fresh 1280 × 720 capture and UI tree
agreed on native Idle at the Mini Game Sigil. The full Conjuration visit
showed its countdown and stopped at its first visual check. It sent no
input. See `.local/heartbeat-20261123-1748/preflight.json` and
`.local/heartbeat-20261123-1748/conjuration.json`.

The retained entry frame contained the same verified MINI pixel shape as
the earlier windowed layout. Its position shifted 38 rows when Windows
removed the title bar. The reader now checks the shape in both measured
layouts and continues to require the title suffix and separate play row.
A centered Idle banner can still be recognized independently when the
sigil title is obscured. The focused replay checks both original frames
and both obscured titles. Formatting and analyzers passed with 271 focused
tests. See `.local/heartbeat-20261123-1748/borderless-fairgrounds-final.trx`.

The next scheduled visit confirmed the borderless sigil and sent one
released interaction. Its frame shows the selector and all eight tiles.
The live reader waited at the selector without choosing a tile. The
coordinator stopped that capture cleanly while no game was running.
The repaired selector uses the measured 38-pixel shift for its three
Tiny OCR rows. The saved frame now verifies the close control and the
Conjuration tile. Covering the footer withholds the selector. The scoped
formatter, analyzers and 272 tests passed. See
`.local/heartbeat-20261123-1808/borderless-selector-final.trx`.

The owner restored 1440p windowed mode during review. At that layout the
current 2544 × 1372 window frame and UI tree agreed on native Idle at the
Mini Game Sigil. A separate controller was unnecessary. The read-only
receipt is `.local/heartbeat-20261123-1808/after-layout-observe.json`.
