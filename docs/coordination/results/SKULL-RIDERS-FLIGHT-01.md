# Skull Riders flight and movement replay

The [minigame research](../../MINIGAME_RESEARCH.md) describes horizontal
movement, temporary lift, and pitfalls and enemy riders to avoid. The
offline planner compares Hold, Left, Right and Lift candidates over matching
time windows. It consumes an observed rider rectangle, arena bounds,
lift readiness, and caller-supplied sweeps for both the rider and hazards.
Sweeps cover the full interval between observations, including any position
uncertainty. No default speed, lift height or threat path is assumed.

The planner rejects options that leave the arena, lose continuity or meet
a hazard inside the supplied margin. The surviving choice maximizes minimum
clearance across the shared windows. Ties favor holding. An unknown hazard
window withholds all proposals. The replay budget caps one evaluation at
four options, 12 windows and 500 ms of cue-relative geometry.

A separate verifier checks the scheduler proposal and release receipt
against a fresh image of the same round. It requires movement in the
commanded direction within the final expected sweep and a supplied time
and displacement budget. One synthetic lift verified 50 px of rise, with
74 ms from cue to observation and 54 ms from release to observation.
These measurements use fixture timestamps. Actual capture cadence, input
response, survival, skull collection and rewards remain open.

This slice sends no game inputs and has no live binding.

All 3,557 full native tests passed, including 24 Skull Riders cases.
Scoped whitespace and analyzer verification passed.

## Confirm movement in the expected end region

Each option now supplies a region that should contain the observed rider at
the end of the move. The region must fit within the final sweep and agree
with the intended direction. An expired sweep horizon withholds the
proposal. Hold still requires an end region that includes the current
rider.

The replay verifier now checks the end region as well as observed
displacement and timing. A frame with a partially completed lift inside
the sweep withheld verification because the rider had yet to reach that
region. A release dated before the proposal also withheld verification.
The complete synthetic lift still measured 50 px of rise, 74 ms from cue
to observation and 54 ms from release. The recorded end region is a
fixture annotation. Actual motion, capture timing and survival still need
gameplay evidence.

All 30 focused and 3,678 full native tests passed. Scoped whitespace and
analyzer checks passed. The receipts are `.local/skull-riders-end-region-focused.trx`
and `.local/skull-riders-end-region-full.trx`. No game client was attached.

## Reserve time for input release and outcome capture

Each movement option supplies two bounds, from proposal to release receipt
and from that receipt to the outcome frame. The policy only ranks a movement
if both allowances fit in the cue-relative hazard horizon after the current
age of the cue. Hold needs no input timing. The verifier uses the proposal's
original allowances, withholding credit for a late receipt or a late image
even when the rider reaches the right end region. The cue-relative sweeps
still need to account for the timing variance covered by those allowances.

The fixture gives a 75 ms horizon and 10 ms plus 54 ms of required time.
The movement can be proposed at a cue age of 11 ms and is withheld at
11.01 ms. The successful fixture still verifies 50 px of rise in 74 ms
from cue and 54 ms from the release receipt. These are synthetic timestamps,
and the receipt supplies no measurement of physical release or game polling.

All 38 focused and 3,737 full native tests passed. Scoped whitespace and
analyzer verification passed. The receipts are
`.local/skull-riders-action-timing-focused.trx` and
`.local/skull-riders-action-timing-full.trx`. No game client was attached.

## Verify contact and collection in replay

The replay requires three distinct frames in the same arena and round.
The rider approaches the tracked skull, overlaps it while it is still
visible, and then appears in a fresh frame where that skull is gone and the
score has risen. The annotations must cover the visible skulls in all three
frames. Missing coverage, a second disappearing skull, or a score change
before contact withholds attribution. The test does not assume a fixed
point award or bind the pickup to an input.

The synthetic pickup took 88 ms from the approach frame and 43 ms from
the contact frame. These are fixture timestamps. A current-client
pickup, scoring cue, survival, and Rewards still need gameplay evidence.

All 52 focused and 3,916 full native tests passed. The warnings-as-errors
build and scoped formatting and analyzer checks passed. Receipts are
`.local/skull-riders-pickup-focused.trx` and
`.local/skull-riders-pickup-full.trx`.

## Competing contact during a pickup

The score increase now withholds attribution when the rider intersects
another tracked skull during the approach, contact or scoring frame. The
synthetic fault cases preserve the target's disappearance and score gain
and add a different visible skull at each of those three points. The
unambiguous sequence still verifies at 88 ms from approach and 43 ms from
contact. These timings belong to the replay fixture.

All 54 focused and 3,955 full native tests passed. The warnings-as-errors
build and scoped formatting and analyzer checks passed. Receipts are
`.local/skull-riders-competing-contact-focused.trx` and
`.local/skull-riders-competing-contact-full.trx`.

## Recheck the original flight evidence

The movement verifier recalculates the selected flight from the recorded
rider, hazard windows, available sweeps and clearance margin. The matched
release and end frame still supply separate outcome evidence. Synthetic
replay changes the proposed region, timing and horizon while preserving an
otherwise acceptable receipt and frame. It also changes the original cue,
lift readiness and a hazard envelope. Each change withholds verification.
The original lift still reports 74 ms from cue and 54 ms from release in
the fixture. Live reaction timing and survival still need recorded play.

The combined offline run passed 103 focused and 4,031 full tests.
The receipts are `.local/idle-focus-and-skull-final-focused.trx` and
`.local/idle-focus-and-skull-final-full.trx`. The warnings-as-errors build,
scoped formatting and analyzers passed.

## Hazard reach from the current frame

The replay can now expand each visible hazard in both directions on each
axis using supplied maximum speeds and position error. Each window covers
where the hazard could reach by its end. The arena clips the expansion, and
windows after the supplied coverage expiry remain unknown. Hazard rectangles
from another image cannot be reused for the current cue.

The synthetic replay initially admitted a lift with a stationary hazard 6 px
from its sweep. The same observed hazard with a supplied horizontal speed of
0.10 px/ms could reach the sweep before the 75 ms window closed, so the
planner withheld the lift. These are fixture inputs. Actual hazard speeds and
capture timing remain unmeasured. All 159 focused and 4,156 full native tests
passed. See `.local/skull-hazard-reach-20261122.trx` and
`.local/skull-hazard-reach-full-20261122.trx`.

## Clearance at the observed end position

Movement verification now also needs a hazard reading from the very same
frame that shows the rider at the expected end position. The new reading
must cover the arena and preserve the requested clearance around the rider.
The original predicted sweep and released receipt still have their own
checks. This verifies the observed endpoint. It supplies no independent
evidence of the rider's position between capture samples.

Synthetic faults preserved the expected movement while placing a newly
seen hazard on or near the rider. Both withheld verification, as did an
unknown hazard inventory, an out-of-bounds hazard, and reuse of the
earlier cue's hazard record. The clear fixture still measured
50 px of rise and 54 ms from release to the later frame. All 136 focused
and 4,201 native checks passed. Scoped whitespace, analyzers and the
warnings-as-errors build passed. See
`.local/20261122-skull-riders-endpoint-coverage.trx` and
`.local/20261122-skull-riders-endpoint-coverage-full.trx`.
