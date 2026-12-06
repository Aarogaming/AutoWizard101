# Hot Shots cue and outcome replay

The [minigame notes](../../MINIGAME_RESEARCH.md) describe a game-window cursor
and a charge-and-release control. The offline planner takes labeled sprite
rectangles, readiness and expiry observations, and a timing sample keyed
to the same layout, image size and cue class. A proposal contains a
point inside the labeled sprite and the sample's hold duration. It fits the
supplied dispatch allowance, hold and release-to-cue allowance within the
visible opportunity. No conversion from charge to projectile velocity is
used.

The planner gives incoming threats priority and withholds scoring proposals
while a defensive cue is unresolved. Other targets require an available
baseline score. Stale state, ambiguous sprite identities, missing timing for
the layout, unknown expiry or a budget that runs out all withhold a move.

The replay checks a matching accepted and released scheduler receipt and a
fresh visual resolution for the same labeled sprite and round. Hits and gem
pickups also require a score increase. A defensive intercept can have a
visual outcome without a scoring change. The synthetic hit case recorded
118 ms from cue to observation and 32 ms after release. These times come
from the fixture. Live capture cadence, charge calibration, actual hit
timing, completion and rewards are unverified.

This slice sends no game inputs and has no live binding.

All 3,583 full native tests passed, including 26 Hot Shots cases. Scoped
whitespace and analyzer verification passed.

## Verify the recorded press and release

The opportunity now reserves the full hold allowance in the supplied
calibration, including tolerance, before a proposal can fit. Verification
requires left-button down and up events from the existing gameplay input
format. The replay supplies those events on the same clock as the frames
and binds the event slice to the cue and proposal. The press has to fit the
dispatch allowance, the hold has to fit the calibrated interval, and the
release has to land inside the target rectangle from the cue. An
intervening focus change, extra click or malformed timestamp invalidates
the held input evidence.

The unchanged outcome checks still require the scheduler's matching
released receipt and an independent result. In the synthetic hit, the
press was at 116 ms, release at 186 ms and the visible result at 218 ms.
The 70 ms hold and 32 ms release-to-result interval come from the event
timestamps. A separate fixture delayed the scheduler receipt by 4 ms and
preserved the 32 ms measurement. These traces contain no live capture
cadence, aiming calibration or client response measurements.

All 38 focused and 3,690 full native tests passed. Scoped whitespace and
analyzer checks passed. The receipts are `.local/hot-shots-charge-trace-focused.trx`
and `.local/hot-shots-charge-trace-full.trx`. The checks ran offline.

## Verify aim on a frame captured during the charge

The replay now repeats proposal admission against the original cue and
selected timing calibration. A release requires a distinct frame captured
after the press and within the supplied aim-age bound before release.
That frame must show the same target, kind and timing class in the same
layout and round. The recorded release point is checked against the target's
updated rectangle. The subsequent resolution needs its own distinct frame.

One synthetic target moved between the original cue and the release. The
updated target rectangle contained the new release point, and the 70 ms
hold and 32 ms release-to-result interval still verified. Missing, stale,
reused, and wrong-round aim frames withheld verification. The fixture's
20 ms aim-age bound is supplied replay data. Current-client target motion,
aim timing, scoring and Rewards remain unqualified.

All 49 focused and 3,926 full native tests passed. The warnings-as-errors
build and scoped formatting and analyzer checks passed. Receipts are
`.local/hot-shots-release-aim-focused.trx` and
`.local/hot-shots-release-aim-full.trx`.

## Score baseline immediately before release

A scoring hit or gem pickup now needs a score reading from the same fresh
frame that verifies aim during the charge. The later result must increase
that score and retain the target-specific visual evidence. The replay
reports both readings and withholds a gain already visible before release.
The defensive intercept still verifies from its visual cue when scores
are unavailable.

The synthetic hit can accept a gain from 25 to 29 after release even if
the original cue showed 20. A 29-to-29 trace with the same hit cue withholds
scoring credit. Missing or invalid pre-release readings also withhold
credit. Current-client score timing remains unmeasured.

All 52 focused and 3,959 full native tests passed. The warnings-as-errors
build and scoped whitespace and analyzer checks passed. Receipts are
`.local/hot-shots-release-score-focused.trx` and
`.local/hot-shots-release-score-full.trx`.

## Recheck the original timing set

Verification reruns shot selection with the original layout calibration set
supplied independently of the proposal. In the synthetic regression, a 70 ms
hold fits a proposed 69 ms or 71 ms calibration within the 1 ms tolerance.
The original set contains 70 and 71 ms samples, and selection chooses 70 ms.
The regression rejected both replacements. The original timing, release aim
and later scoring frame still verify the synthetic shot.

All 54 focused tests passed in 49 ms. The warnings-as-errors Release build,
scoped formatting and analyzer checks passed. The restricted formatter could
not connect to its local named pipe. The scoped retry with local Windows IPC
completed. The receipt is `.local/hot-shots-original-timing-set.trx`.

## Recheck threats and target ownership at release

The fresh aim image now supplies the visible target set from the same frame.
A scoring shot is withheld when that image shows an incoming threat, even
if the initial shot cue was clear. Missing target coverage, duplicate target
identities, and a different target under the release point also withhold
verification. A separate scoring target away from the release point leaves
the original shot eligible. A defensive intercept can still verify without
an available score.

The synthetic hit trace retained the 70 ms hold and 32 ms release-to-result
interval when the fresh image showed a clear shot. This is replay evidence.
Current-client capture cadence, target tracking, and the behavior of a live
charge interrupted by a threat remain unqualified.

All 4,162 full native tests passed. The receipt is
`.local/hot-shots-release-threat-full-20261122.trx`.

## Recheck the remaining target window at release

The aim frame now needs enough remaining target time for the calibrated
release-to-observation allowance. A target can move or disappear earlier
than indicated in the initial cue. The replay still checks the recorded
release point and independent resolution.

The synthetic release at 186 ms accepted a fresh target expiry of 231 ms
with a 45 ms outcome allowance. It withheld 230.99 ms despite an otherwise
valid-looking success frame. It also withheld an outcome that appeared
after the updated expiry. All 132 focused and 4,204 native tests passed.
Scoped whitespace, analyzers and the warnings-as-errors build passed. See
`.local/20261122-hot-shots-release-window.trx` and
`.local/20261122-hot-shots-release-window-full.trx`. The current client
still needs measurements of target motion, aim timing and score outcomes.
