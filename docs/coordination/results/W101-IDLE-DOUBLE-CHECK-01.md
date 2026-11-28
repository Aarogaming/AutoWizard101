# Wizard101 Idle restoration and recheck

The November 21 upkeep receipt shows that Maelstrom sent and released the
wake key but never verified native Idle afterward. The UI tree saw Options
while the captured frames still showed the original Idle image. Later
checks captured a blank client area and sent no input. The owner reported
an inactivity disconnect, signed back in and restored native Idle manually.
The unattended window yielded no completed minigame and no verified potion
refill. The failed upkeep receipt is
`.local/w101-shared-frame-idle-ef7b4c06/idle.json`.

Owned routine finalization now checks Idle again after the first attempt,
including when the first check succeeds. Every attempt reads current
state. An already Idle client requires no input. A fresh, verified Options
screen permits the existing Idle button. The shared control owner, input
release, cancellation and takeover guards still apply. The fairgrounds
visit refreshes its final sigil observation even if it arrived there in
Idle, and its normal cleanup performs the shared recheck. Standalone Idle
and character cleanup also use a separate recheck under the original owner.

The bounded upkeep command now reserves time to recover after a released
wake. Recovery uses the original owner, a new observation directory and
only a verified Options-to-Idle action. It never issues another wake or
reopens Options from an unknown frame. A failed round trip retains its
failure state even when recovery succeeds. Idle admission now requires the
UI tree and a fresh visual Idle observation to agree.

After the owner's manual restoration, the UI tree reported stable native
Idle, menu closed and no loading. The combined probe could not obtain a
usable visual frame. Hook cleanup was confirmed and zero inputs were sent.
Receipt: `.local/w101-reconnected-idle-check-cf46dec7/observe.json`.

A six-second window-only capture recovered 11 current frames after the
earlier read stopped on its activity or ownership guard. The last frame
shows the native Idle banner, the Bastion sigil and four tilted empty
bottles. A separate backend resource watch returned no potion fact because
the current stats layout is unreviewed. The backend sampler verified hook
restoration and sent no input. Receipts:
`.local/w101-reconnected-passive-33e58ab3/recordings/20261121-234455-1adb5082/passive-sample.json`
and `.local/w101-pot-explicit-backend-97177ca0/potion-check.json`.

Quick Refill still prefers qualified backend potion facts. The visual
fallback now checks the lip, body and foot of each of the four tilted
bottles before accepting zero usable bottles. A missing or obscured row
remains unknown. Stock before and after the visit must come from the same
source. The visible 0/4 is a starting measurement, not refill success.

All 258 focused and 3,973 full native tests passed with the archived empty
HUD and earlier bottle-gain recordings enabled. The warnings-as-errors
build, scoped formatting and analyzers passed. Initial navigation replay
assertions still counted one Idle stage and were updated to require both.
Receipts: `.local/idle-double-check-final-focused.trx` and
`.local/idle-double-check-final-full.trx`.

The first user-approved Quick Refill attempt read 0/4 twice from the live
HUD. The requested fresh sigil check after that baseline arrived 304 ms
after capture, beyond the 300 ms limit. The visit stopped before opening
the selector and recorded zero input receipts. The refill and final Idle
were unverified by that visit. Receipt:
`.local/conjuration-verified-zero-refill-55d3427c/visit.json`.
The entry path now waits for a fresh view after the potion baseline and
after the first sigil press. It does not repeat the press while waiting.

The approved retry opened Conjuration and reached level one. The matcher
recorded no card inputs because the preview never yielded a study plan.
It waited while the level timed out. The visit closed High Scores and
returned to the sigil. The first finalizer sent and released the two
required menu actions and verified Idle. The second verified Idle with
zero inputs. The final broad sigil reader labeled the screenshot outside
even though the image shows the Idle banner. The visit did not verify a
refill. Receipt: `.local/conjuration-verified-zero-refill-3090f593/visit.json`.

The revised matcher can build a probe plan when two current board reads
at the same level and score agree on the positions of all hidden cards.
Each probe still needs a current card back, and later score and reveal
checks still govern its result. The revised sigil verifier rereads the
banner region on the same frame before reporting an outside candidate.
Expected stale frames report that a refresh was requested, then retry the
observation while leaving the input pending.

The saved board and banner replays passed in the 152 focused native tests
and the 3,981-test suite. Receipts are `.local/conjuration-live-fault-replay-focused.trx`
and `.local/conjuration-live-fault-replay-full.trx`. The revised matcher has
not played a fresh game since these replay checks.

## November 22 recovery and render-progress guard

The 12:45 a.m. preflight and the later pre-wake frames shared the same image
digest even though their source timestamps advanced. The released 12:50 a.m.
wake was followed by a UI tree showing Options and a capture still showing
the old Idle view. Its same-owner cleanup never found the verified control.
The command reported native Idle unverified and the window later rendered white.

At 1:37 a.m. the original window rendered again at the Bastion sigil. The
visible wizard was awake and the cleaned-up UI reader agreed. One Idle-only
operation used two released inputs to enter Idle. The independent recheck
used zero inputs and confirmed native Idle at 1:38:00 a.m. Eastern. See
`.local/w101-user-idle-recovery-20261122-013705/idle-only.json` and the two
reported Idle artifacts.

The source round-trip requires advancing timestamps and visibly changed Idle
pixels before it can wake. Three matching eligible captures withhold the wake.
A blank client frame also cannot authorize a follow-up Options action from a
UI-tree-only awake candidate. The schedule gives unfinished Idle restoration
priority over gameplay, and skips an early standalone wake when the next
check-in can still meet the 30-minute upkeep interval. The new wake gate is
verified offline, leaving the restored live game in native Idle.
All 150 focused and 4,106 full native tests passed. See
`.local/idle-render-progress-verified-20261122.trx` and
`.local/idle-render-progress-full-20261122.trx`.
