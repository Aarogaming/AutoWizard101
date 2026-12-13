# Wizard101 Player Emulation

Player Emulation is opt-in for supported resumable operations. The control scope
uses the original scheduler lease, exact process/window identity, geometry,
keyboard takeover rules and release acknowledgement. The setting is per data
root and applies when starting a new scope.

After a previously foregrounded game loses focus, an unaccompanied interruption
can trigger one ordinary Windows foreground request following five quiet
seconds. A keyboard event, button click, wheel event, changed foreground window,
changed target, missing owner, or explicit Pause or Stop prevents a reclaim.
Mouse motion by itself is ignored. Windows can refuse the request. When that
happens the routine keeps waiting for the user to bring Wizard101 forward.

The maximum forward motion remains three bounded pulses on one frozen destination.
At a released checkpoint the feedback visit waits outside its active budget.
After the countdown it obtains a fresh pose and discards interrupted displacement
measurements, while retaining its attempt budget. The scope overlay's Pause stays
latched until Play. Stop remains latched even after Play and prevents another
game event. The normal visit finalizer verifies native Idle under the same owner.
Deckbook's queue-level Pause after card is separate.

## Offline verification

The focused Player Emulation, feedback, navigation, settings and Deckbook filter
passed 72 tests. The full source-checkout suite passed 4,448 tests, including the
Spellbook alias editor cases and the recorded Sorcery/Diego inputs. The policy
tests exercise an eligible popup, a refusal without a second request, Alt-Tab,
mouse clicks, a changed foreign window, explicit latches, changed target and
geometry, and stale or uncertain control. They do not reproduce Windows
foreground arbitration.

Local test receipts are `.local/w101-player-emulation-01/focused.trx` and
`.local/w101-player-emulation-01/full.trx`.

## Live Bastion trial

On November 22 at 11:57 p.m. Eastern, the reattached `818dbe66` client
completed a five-second read with five UI trees, 20 loading samples, and
confirmed hook restoration. The zone candidate was the Bastion. The current
position and heading were available as candidates, but the wizard-owner
binding reported `wizard-owner-not-stable`. The actor-owner reader currently
qualifies only image `d410a246`. On image `818dbe66` it cannot publish the
owner-verified moving window. The earlier stale-client attempt exited before
opening its original process.

With a clear lane confirmed by the player, foreground verified, and Player
Emulation enabled in an isolated data root, operation
`19240ad2f00a4f9080a20c753c0b21ca` reached the feedback stage and proposed a
55 ms forward pulse. Its required moving reader ended with a ValueError before
publishing the verified pose-window signal. The pulse receipt was unaccepted
with clean release. The visit returned CLI exit 2, independently verified
native Idle, and retained no running owner. No away-and-back interval was
observed during the trial. Live motion resume and popup activation remain
unqualified. Revalidate same-wizard ownership on this build before retrying
the movement trial.

Receipts: `.local/w101-player-emulation-01/preflight-9b9c4efe/` and
`.local/w101-player-emulation-01/move-c74635a7/`. The latter includes
`trial.json`, `navigation-visit.json` and the moving observer's `read-23`
artifacts. The earlier [Idle-only Alt-Tab check](W101-ALT-TAB-LIVE-01.md) is
independent evidence for the countdown and cleanup boundary.
