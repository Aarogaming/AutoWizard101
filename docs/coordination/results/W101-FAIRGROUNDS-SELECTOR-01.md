# Fairgrounds selector recognition

November 20, 2026. The shared menu reader can now report `wizard101.fairgrounds.selector-visible` when it sees `SELECT A GAME TO PLAY` and at least three different game titles arranged across both menu rows and both sides. The selector search scales with the observed footer and uses the word positions from the existing OCR pass. It adds no capture or OCR pass and emits no click targets. If `YOU ARE IDLE` is also visible, the result retains `NativeIdle` alongside the selector fact. The covered-world sigil prompt is suppressed while the selector is recognized.

The user's fairgrounds screenshot and the [November 8 manual entry report](../../SHARED_OPERATIONS_VALIDATION_20261108.md#brief-live-entry-check) established the text and two-row arrangement. The original screenshot file was unavailable for automated replay. Tests use annotated text positions at 1280 × 720 and 2560 × 1440, one plain synthetic PNG through Windows OCR, and negative cases for sparse, misplaced or invalid words and stale or foreign evidence. The previous 2544 × 1372 Bastion sigil PNG was replayed as an entry regression. The OCR of current-client selector artwork and its behavior across UI scales remain unqualified.

## Verification

- With `MAELSTROM_FAIRGROUNDS_REPLAY_FRAME` set to `.local/bastion-observe-4c42046f/verification-native.png`, ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101FairgroundsSelectorTests|FullyQualifiedName~W101MenuRecognitionTests|FullyQualifiedName~PetDancePostGameTests|FullyQualifiedName~ModuleRecognitionTests'`. Exit 0, 64 tests passed. The receipt is `.local/bastion-observe-4c42046f/fairgrounds-selector-01.trx`.
- Scoped whitespace formatting, whitespace verification, and analyzer verification exited 0.

No live input, focus change, recording, or installation occurred. The next step is the bounded scheduler visit that can save a current-client selector frame and verify its dismissal and native Idle. Game selection and Conjuration board recognition remain separate steps.

## Individual game recognition

The existing OCR pass now reports `wizard101.fairgrounds.game.<id>.visible` for a uniquely recognized title within the verified selector. A missing or ambiguous Conjuration label withholds that fact even when other titles establish the selector. The disconnect modal takes precedence over the selector and its game facts. Individual title facts carry no click target.

Scoped formatting, analyzer verification, and 82 focused tests passed. Tests cover annotated titles at 720p and 1440p, synthetic PNG OCR, retained Bastion sigil frames, and both recorded frames with the disconnect dialog over the selector. Receipt `.local/bastion-observe-4c42046f/fairgrounds-games-verified.trx`. Individual title recognition on unobscured current-client artwork remains unqualified. No live interaction or installation occurred in this pass.

## Named tile positions

The shared reader now records title bounds in their expected selector slots.
Column boundaries scale relative to the recognized footer and give minigames
a common position lookup. The retained 2544 × 1372 Bastion selector
supplies the Sorcery Stones tile in the upper row's second column and Potion
Motion in the lower row's third column. Synthetic 720p and 1440p cases
move the Sorcery Stones title into a neighboring column and check that its
expected slot stays unconfirmed. The named labels support a future owned capture
visit with a fresh confirmation pair.

The Bastion replay produced two OCR substitutions, `STOÆS` and
`DIÆLING`. Their full game titles qualify only in the expected row and column.
The replay resolves Sorcery Stones, Potion Motion and Dueling Diego. All 3,464
native tests passed, with scoped formatting, analyzers and board validation.

## Named Choo-Choo Zoo selector replay

The saved Tiny selector places Choo-Choo Zoo in the lower row's second
column. All eight names use the same footer-relative slot checks. The named
reader uses a separate shaded red X check before it exposes the requested
selection control, and publishes no control for other games. The live
Potion Motion and Conjuration capture entry points continue to use their
existing readers. The named reader is available for a future scheduled
capture visit and sends no input.

The selector replay passed on two distinct retained 2544 × 1372 Tiny frames.
An obscured close glyph yields visibility without a selection control. See
[Choo-Choo Zoo replay and frame digests](CHOO-CHOO-TRACK-01.md).

## November 22 shared instructions inspections

The shared scheduler now takes an exact instructions-only game ID for
Sorcery Stones, Choo-Choo Zoo, Doodle Doug, Skull Riders and Hot Shots.
The click requires the game title at its known slot and a separate close
control on two current frames. The instructions require the exact title,
page marker and an independently observed close glyph. No Play action is
authorized in this mode. The original Sorcery Stones CLI flag is an alias.

Both saved frames from the 1:47 a.m. Conjuration incident pass the focused
named selector with the expected tile and verified close. The runtime now
uses this reader for Conjuration and checks for the requested tile across
the confirmation attempts. A capture visit that saves zero frames now
reports failure even after successful Idle cleanup. All 367 focused and
4,116 full native tests passed in `.local/fairgrounds-all-inspect-verified-20261122.trx`
and `.local/fairgrounds-all-inspect-full-20261122.trx`.

Live preflight withheld input while the wizard was in combat. All four new
instructions paths remain pending live qualification.

## November 23 Bastion selector at the smaller capture size

After the live 1282 × 759 visit opened the selector, the original reader
withheld the tile and close controls. The focused replay uses the retained
post-open frame `pending-Unknown.bmp` from operation
`32224de5049d430193d235bce732f39b` under
`.local/w101-fairgrounds-checkin-1441/visit-data/operations/`.

The named selector now tries separate footer and tile-row crops at that
capture size when the original read is unknown. Diagnostic OCR read the
footer as `S&ECT A TO PLAY`, the upper-right label as `CONOR-RATION` and
the Potion Motion label as `POT'ON MOTION`. The fallback corrects those
exact words within their respective crops and preserves their bounds. The
existing verifier still requires the footer, label evidence across both
rows and columns, the requested tile in its expected slot, and a separate
red X before it yields a tile control.

All 17 focused tests passed with the small-window fixture enabled. The
saved frame verified the Conjuration tile and the separate close control.
Covering the footer in a test copy withheld the selector. See
`.local/w101-fairgrounds-checkin-1504/small-selector-aliases.trx` for the
passing run and `small-selector-diagnostics.trx` for the preceding OCR
diagnosis. The change still needs live qualification on fresh frames.
