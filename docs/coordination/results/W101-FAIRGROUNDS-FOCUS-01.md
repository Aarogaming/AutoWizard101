# Fairgrounds focus and prompt readiness

November 20, 2026. The fairgrounds CLI now accepts the existing `--activate-when-quiet true` opt-in. The manual-focus default still waits for the selected window. The shared one-request gate checks that keyboard and mouse activity and the current foreground window remain stable for five seconds. An unavailable activity reading, held input, a changed foreground window, or a pending recovery prevents the request. Once the game is in front, the visible countdown and existing input checks still apply.

## Live admissions

The two-second preflight observed the same exact Wizard101 window at the sigil in native Idle. Both subsequent CLI attempts reached the countdown and produced a first game frame. The activation receipt was absent on both, so automatic Windows foreground activation remains unqualified. Both attempts exited 2 before X. Their visit receipts show zero dispatched inputs and no selector, dismissal, or cleanup claim.

The first attempt's original window frame visibly showed `MINI GAME SIGIL`. The reader found `MINI`, `SIGIL`, and `Press … or … to Play`, but omitted the decorative middle word. The fallback now accepts that omission only when the title gap is consistent with one word, no conflicting OCR word occupies it, and the complete play row aligns below. Replay of both the original capture and the prior video-derived frame passes. The second live attempt recognized the sigil and Idle but still withheld X at the frame admission check. Both live source frames have SHA-256 `7cb5c5d866bf3c6b4026ea950fa0b0ca565ebefafad98f4bb764072755737461` and different source timestamps.

The earlier receipts did not separate elapsed frame age and control readiness. The updated receipt now records both alongside the freshness and receipt-order decisions. Use those fields to diagnose the remaining admission issue before changing the input budget. The two captures showed native Idle, and no cleanup input, minigame selection, or installation occurred.

## Verification

- The OCR regression first reproduced against `MAELSTROM_FAIRGROUNDS_CAPTURE_FRAME` with `dotnet test … --filter 'FullyQualifiedName~SavedFairgroundsSigilReplays'`. Exit 1, the directly captured fixture failed. Receipt `.local/fairgrounds-focus-trial-01/fairgrounds-focus-prompt-before.trx`.
- With both `MAELSTROM_FAIRGROUNDS_REPLAY_FRAME` and `MAELSTROM_FAIRGROUNDS_CAPTURE_FRAME` set to the retained images, ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101Fairgrounds|FullyQualifiedName~MaelstromCliTests|FullyQualifiedName~W101ForegroundAdmissionTests|FullyQualifiedName~W101ControlScopeTests|FullyQualifiedName~W101MenuRecognitionTests'`. Exit 0, 158 passed. Receipt `.local/fairgrounds-focus-trial-01/fairgrounds-focus-diagnostics.trx`. Scoped formatting and analyzer verification exited 0.
- Live evidence resides in `.local/fairgrounds-focus-trial-01/` and `.local/fairgrounds-focus-retry-01/`. Each retains the CLI receipt, exact countdown placement and render, first frame, and no-input visit receipt.

## November 23 scheduled activation

The existing 20-minute check now opts in to quiet foreground activation for
eligible Fairgrounds or Idle recovery visits. It uses the exact current
window, process ID and start timestamp. The activation attempt records
`foreground-admission.json` under the scheduled operation. If Windows
refuses foreground before input, the coordinator uses the stop file and
awaits the cancellation receipt. Later check-ins can try again when the
target is current and the desktop is quiet.

The final check now evaluates Pause, geometry, heartbeat, and held switch
modifiers even while another window is in front. This closes a gap between
five-second quiet admission and the actual request. The synthetic regression
changes each guard after a valid quiet interval and verifies that the request
is withheld. Windows activation acceptance remains a live check.

Scoped whitespace and analyzers passed. The 209 focused tests and all 4,535
native tests passed. Receipts are in `.local/w101-scheduled-focus-recovery-01/`
as `focused.trx` and `full.trx`. No new live input or foreground request
ran during this verification.

## November 23 window-layout recovery

After a released input, normal recovery allows 15 seconds for the admitted
layout to return. Opt-in Player Emulation keeps checking transient drift
while the target and input owner remain valid and the watchdog is healthy.
The guarded launcher can bring the original window forward and request its
saved normal or maximized Windows placement. The observed client and capture
sizes must match the admitted sizes before a new countdown and fresh evidence.
These source changes do not verify live Windows placement or change the
in-game fullscreen option.

The interrupted Potion Motion visit had a released final drag. The
subsequent owner-side restoration was confirmed by a UI tree and a separate
game-window still showing native Idle at the Mini Game Sigil. The HUD now
showed two usable potions. The interrupted visit never recorded Rewards, so
this cannot attribute the increase to a verified Maelstrom Rewards action.
The post-visit evidence is in `.local/w101-fairgrounds-checkin-1338/`.

Scoped formatting and analyzer checks passed, followed by a warnings-as-errors
build. The 290 focused tests and all 4,540 native tests passed. See
`window-recovery-focused.trx` and `window-recovery-full.trx` in the same folder.
