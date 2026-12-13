# Live waypoint and solo combat preflight

## Waypoint on the current client

On November 23, the preflight on build `818dbe66` recorded four UI trees and
16 loading observations. It confirmed a stable actor and stats owner in The
Hive, a clear loading flag, and clean observer restoration. The operator
confirmed a clear lane before the movement test. Maelstrom gave advance notice
and used the native countdown and existing single input owner.

The 95-unit feedback waypoint completed with 55 and 38 ms forward pulses.
Both receipts confirm input release. Two fresh positions were within 3.44
units of the frozen target. The visual and backend checks agreed on native
Idle. The CLI exited 0 and supplied a second cleanup receipt verifying Idle.
There was no recorded movement-resume checkpoint in this run.

Four accepted pose reads took 3.70–3.88 seconds each under the scoped reader.
The resulting poses were 547–605 ms old at validation. Planner time was under
0.5 ms per decision. These timings measure this CLI run on one machine.

Local evidence lives under `.local/w101-waypoint-resume-live-5e771af7/`.
`waypoint-invocation.json` and `waypoint.json` identify the visit and its
exit status. The operation directory contains the countdown placement,
control policy, move/release receipts, pose timings and Idle checks.

## Supervised Alt-Tab retry

The first retry was cancelled before the movement stage to increase the first
pulse at the operator's request. The longer trial proposed 80 ms on a 100-unit
waypoint and measured 68.88 units of progress. The pulse release was confirmed.
The pre-input observation for a 28 ms correction failed on the control readiness
check and produced no dispatch receipt. The 50 ms foreground sampler continued
to see Wizard101 throughout the run. Consequently the event cannot count as a
focus loss or resume. The scheduler returned exit 2 with Idle unverified. The
operator reported an in-game help request and retained control.

See `resume-retry/trial.json` and `resume-longer-step/trial.json` under the same
local evidence root. Their linked operation reports distinguish cancellation,
measured displacement, release, and incomplete finalization.

## Solo cast preflight

The read-only `combat-preflight.json` observation confirmed the same wizard
owner as the waypoint preflight. Eight UI trees and 32 loading samples completed
with a restored hook and clean disconnect. The wizard was in native Idle with
no visible planning hand. There were zero card or participant candidates and no
round. The Battle host still requires a qualified live turn adapter. No cast was
attempted.

## Read-only Team Up observation

The player chose observation-only during the help encounter. The paired
recording exited 0 and verified 17,139 video frames over 300.23 seconds, with
zero queue rejects. Four observer windows completed and the fifth was stopped
at the recording boundary. All five confirmed hook restoration and cleanup.

At about 16 seconds the camera shows a seven-card planning hand, the selected
wizard, an ally, and the boss. The paired backend sample also returned seven
candidate cards and rejected all three participants at the visibility flag.
The displayed `30` is the turn timer. Across 296 UI trees and 1,177 loading
samples, 119 observations showed the planning hand. There were 607 candidate
card observations, zero accepted participants, zero decoded rounds and 366
visibility-flag rejections. Counts include repeat observations.

Local evidence is in `paired-combat-coaching/`, including `encounter.json`,
`video/result.json`, `reviewed-planning-frame.png`, and the backend traces.
The observation sent no game input. The visible group fight does not qualify
an ordinary solo turn.

The proposed manual coaching overlay can use a read-only Rust planning result.
A gold highlight requires a current planning round and a verified client-pixel
rectangle for the recommended card. It should clear on a new round, hand change,
or when observation becomes stale.
