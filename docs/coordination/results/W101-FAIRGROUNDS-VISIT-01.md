# Fairgrounds selector visit through the scheduler

November 20, 2026. A prepared fairgrounds visit now runs through the shared `OperationScheduler` with one input lease. It requires the current sigil prompt, allows one X, and requires a newer selector frame before it considers a dismissal. It proposes one dismissal only when that same frame has a separately verified close control. A subsequent fresh frame must show the sigil again. If the wizard is awake, the shared Idle fail-safe can attempt one cleanup under the same owner. A newer frame must then show native Idle and the sigil before the visit completes. The receipt records open, dismissal, and Idle separately, with evidence timestamps and action-release results.

The tests use simulated transports under the real scheduler. They cover pre-existing Idle, rejected X, stale or foreign selector frames, missing close evidence, user takeover, uncertain input release, and a completed Idle callback whose next frame still shows the selector. No game inputs were sent. The production selector reader currently supplies scene evidence only. The visit has no live CLI binding yet. Bind the visual close control and the existing foreground/countdown scope before a live trial, then qualify the selector and cleanup against current game frames.

## Verification

- Set `MAELSTROM_FAIRGROUNDS_REPLAY_FRAME` to the retained Bastion sigil PNG and ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101Fairgrounds|FullyQualifiedName~W101MenuRecognitionTests|FullyQualifiedName~W101RoutineIdleTests'`. Exit 0, 58 passed, including 11 scheduler visit cases. Receipt `.local/bastion-observe-4c42046f/fairgrounds-visit-01.trx`.
- Scoped whitespace formatting, whitespace verification, and analyzer verification exited 0.

## November 22 gameplay completion

The retained Sorcery Stones instructions receipt has three accepted and
released actions. They open the selector, select Sorcery Stones, and close
the instructions. It records zero board frames, no gameplay outcome, and
verified native Idle. Its generic completion message obscured that scope.
The receipt is `.local/fairgrounds-chain-20261122-022109/operations/023f5f4382e7406f8d554a7ac3a87e33/fairgrounds-visit.json`.

The visit now records `visitMode`, `gameOutcome`, and `idleVerified`
independently. The Conjuration matcher supplies the actual match and natural
result checks for Full Game. The scheduler tests exercise the same preview
and cleanup with and without gameplay verification. They also cover a
missing tile with verified cleanup and confirm that the selector was closed
without dispatching Play. The earlier 11,356-point live Conjuration receipt
contains both matcher checks. The current revision was tested offline.

The warnings-as-errors test build, scoped whitespace, scoped analyzers,
258 focused tests, and all 4,165 native tests passed. Receipts are
`.local/20261122-fairgrounds-gameplay-outcome-focused.trx` and
`.local/20261122-fairgrounds-gameplay-outcome-full.trx`.

## Confirmed loading requires a fresh scene

When the client observer confirms loading, the transition continues
observing even if a frame resembles the next expected scene. Once the
client reports loading complete, the visit requests another frame and
requires its capture time to be newer than that reading. A persistent
loading report remains bounded by the transition retry limit. These checks
run under the same input owner and preserve the existing focus guard.

The synthetic Conjuration replay showed recognizable instructions during
loading, then delivered one frame captured before the clear reading.
Maelstrom pressed Play on the first valid post-clear observation. All 128
focused and 4,196 native tests passed. Scoped whitespace, analyzers and
the warnings-as-errors build passed. See
`.local/20261122-fairgrounds-client-loading-fence.trx` and
`.local/20261122-fairgrounds-client-loading-fence-full.trx`.

## Cleanup after an unconfirmed Play

When Play cannot be confirmed and its input was released, the visit
requests a fresh scene before cleanup. A recognized game panel can be
closed through its verified control. An already-visible sigil or selector
can resume the corresponding cleanup path. The original gameplay attempt
remains failed even when both native Idle checks succeed. An unconfirmed
release puts the input owner into recovery and prevents further actions.

Replay covers a rejected Play followed by visible instructions, a rejected
Play followed by a visible board, and a Play with unconfirmed release.
All 216 focused tests and 4,210 full native tests passed. The scoped
whitespace and analyzer checks and warnings-as-errors build also passed.
See `.local/20261122-fairgrounds-play-reconcile.trx` and
`.local/20261122-fairgrounds-play-reconcile-full.trx`. No live game input was sent.

## Verify the scene after an unconfirmed exit

A rejected exit receipt with verified release now leads to a new observation.
The visit can confirm a selector dismissal or a game-panel transition from
a newer frame, then finish its usual native Idle checks. The receipt still
shows that the transport rejected the action. An unchanged selector, a
pre-receipt frame, or unconfirmed release withholds success. No branch
repeats the uncertain exit click. Gameplay credit still requires its own
outcome evidence.

Offline replay verified selector and Conjuration board exit after rejected
receipts. Repeated selector frames and frames timestamped at the receipt
withheld completion. All 220 focused and 4,214 full native tests passed.
Scoped whitespace, analyzers and the warnings-as-errors build passed. See
`.local/20261122-fairgrounds-exit-reconcile-final.trx` and
`.local/20261122-fairgrounds-exit-reconcile-full.trx`.

## November 23 loading handoff

The transition reader now applies its existing 24-retry ceiling when it
has fresh visual loading evidence, including Conjuration with an unknown
backend loading read. Confirmed backend loading uses the same ceiling.
The visit reports `loading-transition-unverified` with the stage, retry
count and evidence sources, and withholds subsequent game input. An
observed inactivity dialog retains its separate `inactivity-disconnected`
outcome. This handoff establishes incomplete transition evidence. It
does not establish why Wizard101 failed to advance or the state of its
server session.

The visual-only and backend-only loading cases stop after two released
startup inputs with no Play retry or Idle action. The loading-clears and
disconnect fixtures still pass. See
`.local/w101-scheduled-focus-recovery-01/focused.trx` and `full.trx`.

## November 23 recovery after lost game observation

A layout or readiness interruption at the board handoff now preserves
the original owner long enough to refresh the scene. The visit may handle
a verified terminal panel and separately confirm Idle at the sigil. A
fresh active board in natural-finish mode keeps recovery pending. No close
action is chosen solely because observation failed. The report includes
`idleRecoveryPending` when input may have changed the scene and the visit
cannot confirm Idle. The regression exercises both a recovered sigil and
an active board, and preserves the incomplete gameplay result in each.
