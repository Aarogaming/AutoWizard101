# Doodle Doug maze and movement replay

The [minigame research](../../MINIGAME_RESEARCH.md) records four-direction
movement, gem collection and moving enemies. The offline planner consumes a
labeled maze, the player's known cell, and hazard cells for each proposed
movement window. A hazard window covers the origin and destination for the
whole move, including any tracked enemy or other observed danger. The
planner treats an unknown window as missing evidence. It does not assign a
walking speed, enemy trajectory or hazard duration.

The search visits up to 24 movement windows on a maze at most 32 × 32. It
chooses the shortest path to an observed gem that fits the supplied windows
and returns its first step. New obstacles and hazard windows can change
both that step and the target gem. Walls, unlabeled cells and incomplete
windows can withhold the move.

The result verifier requires the accepted and released scheduler receipt,
the same bound maze and a fresh frame with the expected player cell. It
records the cue-to-observation and release-to-observation intervals.
Collection requires disappearance of the destination gem on that frame.
The synthetic example recorded 68 ms and 48 ms respectively. Those are
fixture timestamps. They supply no measured live capture or reaction time.

Current geometry, locomotion timing, cue-to-outcome latency and independent
end-of-game and rewards evidence need captured gameplay. This slice makes
no live input available.

All 23 focused and 3,533 full native tests passed. Scoped formatting and
analyzers passed.

## Bind hazard windows to the recorded clock

Hazard windows now carry start and end timestamps on the same clock as the
maze cue. The timeline must refer to that exact image and visit. Its
windows must be contiguous and cover the supplied traversal budget. The
first window must already be active and still leave enough time for one
move. A window with unknown hazard coverage withholds any route through
it. The planner still proposes one step and requires a new observation
before proposing the next one.

A rehearsal with the same player and maze produced its normal route with
current windows and withheld it for a different image, expired coverage,
or a gap between windows. In the synthetic pickup case, the cue was at
100 ms, release at 120 ms, and the pickup frame at 168 ms. Verification
withheld a frame after the first window's 200 ms deadline and a receipt
dated before the proposal. These clocks come from the fixture. There is
still no measured live traversal, capture cadence or reaction latency for
this game.

All 36 focused and 3,672 full native tests passed. The receipts are
`.local/doodle-doug-hazard-timeline-focused.trx` and
`.local/doodle-doug-hazard-timeline-full.trx`. Scoped formatting and
analyzers passed. No game client was attached.

## Build traversal windows from annotated enemy tracks

The replay can now combine several timestamped enemy samples into one
traversal window. A segment needs a reviewed bound of at most one
cardinal cell of motion and explicit coverage for other hazards. The
window blocks the cells covered by the segments that overlap it. If a
tracked enemy disappears, changes identity, jumps beyond the supplied
bound or enters a long sample gap, the overlapping windows stay unknown.
Windows that extend beyond the footage also stay unknown.

In the synthetic rehearsal, two sample intervals put an enemy across
the first direct approach. The planner took the lower route to a
different gem. A second set of tracks kept the enemy clear of the
approach and selected the direct route. This uses reviewed intervals
from replay. Real enemy recognition, movement bounds and capture
cadence still need gameplay footage.

All 46 focused and 3,729 full native tests passed. Scoped whitespace and
analyzer verification passed. The receipts are
`.local/doodle-doug-enemy-track-focused.trx` and
`.local/doodle-doug-enemy-track-full.trx`. No game client was attached.

## Confirm the last gem on the same maze

The movement verifier now checks that known wall cells agree between the
pre-move and post-release frames. It confirms a maze clear only when the
accepted movement collects the destination gem, the first frame shows
exactly one gem, and the second shows none. Both frames must cover every
maze cell for this stronger result. An occluded tile or another gem leaves
maze completion unknown even if the movement and its pickup are verified.

Synthetic fixtures cover the only gem, a second gem still present, an
unexplained second disappearance, missing coverage before or after the
move, and changed walls. Maze completion here is distinct from seeing a
level transition, High Scores, or Rewards. Current-client footage still
needs to establish those scenes.

The warnings-as-errors build and scoped formatting and analyzer checks
passed. The focused suite passed 52 tests and the full suite passed 3,903.
Receipts are `.local/doodle-doug-final-gem-focused.trx` and
`.local/doodle-doug-final-gem-full.trx`.

## Original hazard evidence for a verified move

Replay reconstructs the movement from the original maze, hazard timeline
and traversal budget. It requires that plan to match the released input and
the new position. Synthetic cases withhold confirmation when a changed
deadline would accept a late frame, a different gem is named, or the supplied
hazards no longer admit the original step. A timeline from different source
pixels and a traversal budget that exceeds the window also withhold the
result. The 68 ms cue and 48 ms release intervals remain replay values.

All 56 focused and 3,952 full native tests passed. The warnings-as-errors
build and scoped whitespace and analyzers passed. Receipts are
`.local/doodle-doug-original-hazard-focused.trx` and
`.local/doodle-doug-original-hazard-full.trx`.

## Wait for a moving hazard

The route search can stay in a known safe cell for one observed hazard
window. A wait has no input action and ends at the window boundary.
Replay replans from a new maze observation at that boundary. A wait
still needs a complete route to a known gem in the supplied windows. The planner
withholds it when the current cell is threatened or a later window is
unknown.

The synthetic corridor fixture holds for the window ending at 200 ms,
then finds a movement from the fresh boundary frame. It supplies no
measured live hazard or traversal timing.

All 58 focused and 4,022 full native tests passed. Scoped whitespace,
analyzers and the warnings-as-errors build passed. The receipts are
`.local/doodle-doug-wait-focused.trx` and `.local/doodle-doug-wait-full.trx`.

## Enemy reach from the current image

The planner can now build hazard windows from one maze image and its enemy
positions using a supplied minimum time per cardinal cell. It reserves the
first step immediately because the current read may catch an enemy about
to cross a cell boundary. Later windows add every cell the enemy could have
reached by their deadlines. Walls stop expansion, and an unknown tile may
be open to an enemy. Coverage beyond the supplied expiry stays unknown.

The synthetic replay retained a route to a gem behind a wall and withheld
a corridor route that depended on an enemy leaving. It also withheld the
bound for unknown enemy coverage, unknown other hazards, or a missing time
limit. The fixture uses supplied limits and makes no claim about live enemy
speed. All 157 focused and 4,154 full native tests passed. See
`.local/doodle-enemy-reach-verified-20261122.trx` and
`.local/doodle-enemy-reach-full-20261122.trx`.

## Stage result after the final gem

A verified last-gem pickup now supplies the start of the stage-result
check. The original level read must come from the same approach frame.
A distinct, fresh frame from the same visit must then show the next
sequential level or independently observed Rewards. The result stays
unknown when the pickup left a gem, the level or panel cues conflict, the
image repeats, or the new frame falls outside the observation window.

The synthetic maze cleared at 168 ms, with the two result cases confirmed
on a new frame at 400 ms. The 232 ms interval is a fixture value. All 142
focused and 4,196 native checks passed, including unknown and conflicting
result cases. Scoped whitespace, analyzers and the warnings-as-errors build
passed. See `.local/20261122-doodle-stage-followup.trx` and
`.local/20261122-doodle-stage-followup-full.trx`. Current-client footage
is still needed to confirm these cues and measure real timing.
