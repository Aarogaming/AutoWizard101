# Choo-Choo Zoo offline track planner

The existing [minigame research](../../MINIGAME_RESEARCH.md) records ordinary
track rotations, collection before castle arrival and the ban on rotating
occupied tiles. The planner consumes a labeled board and a known, committed
train exit. Unknown or junction tiles stay out of scope. Each tile's
permission to rotate comes from the observation supplied by the caller.

The bounded search connects reciprocal ports and chooses a path to an
observed animal, then to the castle once the next observation shows no
remaining animals. An animal route requires a connected tile beyond the
pickup so that the next observation can occur before another required
turn. The search favors fewer clicks and uses path length to resolve ties.
It stops after 2,048 expansions. A complete hypothetical route exposes
just the first required quarter-turn and the expected orientation after
that click. The caller must recheck the tile and train state before another
turn. A route that needs zero rotations produces no click proposal.

Synthetic fixture boards cover clockwise and counterclockwise rotation,
two separate proposals for a half-turn, occupied or uncertain tiles,
animal-before-castle order and replanning after collection. The planner
never infers train speed or promises the available time for a click.
Current board geometry, train position and direction, inter-tile timing,
and independent collection and castle receipts remain open. No Wizard101
session was attached.

All 13 focused native tests and all 3,506 full native tests passed. Scoped
whitespace and analyzer verification passed.

## Saved selector and capture-visit rehearsal

The named fairgrounds reader uses the shared title and position checks on the
saved 2544 × 1372 Tiny selector. It reports the lower row's second game,
Choo-Choo Zoo, with a separate scene-local close glyph. The real disc uses
shaded edges, so this read uses the existing shaded-artwork match. Covering
the glyph with an opaque patch keeps tile visibility and withholds controls.
Moving the title to the next column withholds the named tile.

The shared capture visit has a Choo-Choo Zoo profile. Synthetic scenes
exercise the chosen game, Play, capture, board closure, High Scores closure,
and observed native Idle under the same input owner. An unverified exit
on the instructions panel withholds Play. Current instructions, board
geometry and train cues still need independent footage. No live route or
CLI command was enabled.

The two retained selector frames came from the Potion Motion
`20261120-234123` and Conjuration `20261120-213936` visits. Their SHA-256
digests are `fe73a24814dc7a37675b01859aaee6d7d5a7cbcb9a12b12a9e4847c3ea621bf1`
and `fbc31346177174d0b1a9f92fdf8bb55a5fcaa300550ebb797b68cae7cfd44f07`.
Both frames resolved all eight slots. The full native suite passed all
3,510 tests. The second frame and retained disconnect regression passed
18 focused tests. Scoped whitespace and analyzers passed.

## One quarter-turn with a supplied train-arrival bound

The replay now admits a turn only when the planned tile has an earliest
train-arrival estimate bound to the same fresh observation. The dispatch
and result-observation budgets must both fit before that estimate. Each
direction has its own action identifier for matching the released receipt.

To verify a turn, a newer image in the same visit and layout must show the
expected new ports on that exact tile after release. The read has to fall
within the observation budget and before the train can arrive. Rejected
receipts, unreleased input, unchanged image bytes and the wrong tile or
orientation leave the outcome unknown.

The synthetic passing trace places the cue at 100 ms, release at 120 ms,
and the confirmed rotation at 155 ms. It reports 55 ms from cue to visual
confirmation and 35 ms from release. These are replay values. The saved
selector has no gameplay motion with which to establish train deadlines.
Current-client train timing, an observed animal pickup, and castle arrival
still need gameplay footage.

The first offline run rejected a fixture with an unsupported frame-origin
label. The corrected replay uses the shared manual-annotation origin and
includes a separate case for invalid provenance. All 36 focused tests
and all 3,659 full native tests passed. The focused receipts are
`.local/choo-choo-turn-focused.trx` and
`.local/choo-choo-turn-focused-verified.trx`. The full receipt is
`.local/choo-choo-turn-full.trx`. Scoped whitespace and analyzer checks
passed. No game client was attached for this run.

## Confirm an animal pickup after the train leaves the tile

The replay checks three timestamped images from the same visit and
layout. The first shows the animal and the approaching train, the second
places the train on the animal's tile, and the third places the train on
the next connected tile and shows the animal's tile clear. Each sample
must follow within the supplied replay gap limit. The connecting track
ports must agree with the observed crossing and departure.

An animal hidden while the train occupies its tile can remain unknown.
Pickup confirmation waits for an exposed tile where the animal is
observed absent. A skipped crossing, blocked connection, duplicate
image, expired sample or uncertain animal still withholds confirmation.
The synthetic replay confirmed pickup 130 ms after the approach sample
and 70 ms after the crossing sample. Those fixture intervals measure
the observation sequence. Actual train timing, castle completion and
Rewards still need gameplay footage.

All 51 focused and 3,719 full native tests passed. Scoped whitespace and
analyzers passed. The receipts are `.local/choo-choo-pickup-focused.trx`
and `.local/choo-choo-pickup-full.trx`. These checks ran offline.

## Castle arrival replay

The replay verifies that the train crossed a connected edge from the last
approach tile onto the castle. It requires a fresh second image from the
same visit and layout, plus confirmed animal coverage with none remaining.
An empty set from an incompletely observed board withholds confirmation.

The synthetic arrival took 70 ms from the last approach frame. Fault cases
covered a missing animal count, animals still on the board, disconnected
ports, missed approach, and stale or mismatched frames. All 62 focused tests
passed. The receipt is `.local/choo-choo-castle-focused.trx`. Castle arrival,
level advancement, and Rewards still need current-client footage.

## Stage evidence after castle arrival

Replay now binds the previous level to the original approach image from a
verified castle arrival. A distinct, fresh post-arrival image must show
the next sequential level or an independently annotated Rewards panel.
The Rewards panel may hide the previously displayed level. Missing panel
state, a different visit, repeated pixels, a late timestamp, and an unchanged
level leave the stage unverified.

The two synthetic success cases show a new level or Rewards 320 ms after
castle arrival. That interval belongs to the fixture. The new gate does not
yet have current-client gameplay footage or a live reader for those panels.

All 75 focused and 3,898 full native tests passed. The receipts are
`.local/choo-choo-stage-focused.trx` and `.local/choo-choo-stage-full.trx`.

## Original board and arrival evidence for a turn

Turn verification reruns the route planner against the original labeled
board and tile arrival window. The released input and the later tile read
must match that proposal. Synthetic replay rejects agreement between a
rewritten proposal and tile read when the source board supports a different
tile or port pair. Changed source frames, board reads and arrival deadlines
also withhold confirmation. The original timing fixture still measures
55 ms from cue to observed turn and 35 ms from release.

All 81 focused and 3,947 full native tests passed. The warnings-as-errors
build and scoped whitespace and analyzer checks passed. Receipts are
`.local/choo-choo-original-turn-focused.trx` and
`.local/choo-choo-original-turn-full.trx`.

## Final animal pickup at the castle

When the last animal is one tile before the castle, the first frame
that exposes the cleared pickup tile can already show the train at the
castle. The pickup verifier now returns both outcomes when the approach
had complete animal coverage, the train crossed the animal tile on a
connected track, and the next frame shows that tile clear as the train
reaches the castle. With incomplete coverage it verifies only the
individual pickup.

The castle outcome keeps the crossing and arrival frames. A later,
distinct image still supplies the level or Rewards result. Synthetic
replay covers arrival on the same frame as pickup confirmation, a
remaining animal, and a train that continues onto a regular track tile
before the castle. The current-client timing remains unmeasured.

The fixture measures 70 ms from crossing the pickup tile to the castle
frame. The separate stage image follows 320 ms later. All 83 focused
and 4,020 full native tests passed. Scoped whitespace, analyzers and the
warnings-as-errors build passed. Receipts are
`.local/choo-choo-final-pickup-focused.trx` and
`.local/choo-choo-final-pickup-full.trx`.

## Lower bound on the next tile arrival

The replay derives an earliest arrival for the immediately adjacent tile from
two distinct readings on the same occupied track segment. Supplied limits
bound maximum speed, position error, and observation lag. The estimated
deadline subtracts lag and uses the shortest distance consistent with the
latest reading. It withholds a window when motion is unresolved, the train
already changed tiles, the observations disagree, or the lower bound has
already passed.

In the synthetic fixture, the cue at 100 ms yields an earliest arrival at
195 ms. The existing scheduler gate admitted a turn with enough dispatch and
verification time and rejected one that exceeded that deadline. Those numbers
come from supplied replay limits. Current-client motion and capture limits
remain unmeasured. All 189 focused and 4,150 full native tests passed. See
`.local/choo-motion-arrival-20261122.trx` and
`.local/choo-motion-arrival-full-20261122.trx`.

## Animal coverage at the castle

The original board observation now carries whether all animals were
accounted for. The route planner, turn verification, pickup confirmation,
and castle verification use that same coverage fact. With partial coverage,
the planner can collect a visible animal when it has another connected tile
before the castle. It withholds a route when no animals are visible or when
the next tile after pickup would be the castle. Replay also withholds credit
for a recorded turn if the original observation lacks the coverage needed
by that route. All 191 focused and 4,152 full native tests passed. See
`.local/choo-coverage-20261122.trx` and `.local/choo-coverage-full-20261122.trx`.

## Turn admission at the immediately adjacent tile

The route can retain a planned rotation farther ahead. Turn admission now
requires its arrival window to target the tile immediately ahead of the
train in the observed committed direction. The replay verifier uses the
same rule when checking the original proposal and release.

A synthetic train started one tile before a straight and two tiles before
a needed rotation. Relabeling the first arrival window as the later tile
withheld both the proposed turn and a matching-looking release and tile
read. A fresh observation one tile farther along admitted the same turn
with its own arrival window. All 164 focused and 4,182 native checks
passed. Scoped whitespace, analyzers and the warnings-as-errors build
passed. See `.local/20261122-choo-choo-adjacent-arrival.trx` and
`.local/20261122-choo-choo-adjacent-arrival-full.trx`.

## Arrival budget for a reversed track

A reversed corner can need two quarter-turns to connect. The first edit
may leave the track unusable. The planner now admits that route only if
the time before the train can enter the tile allows dispatch and a fresh
observation for each turn. It can select a route needing only one turn on
the next tile when the shorter deadline permits that route. Each proposal
still sends at most one turn and the second needs updated track evidence.

The synthetic 65 ms per-turn budget withheld a two-turn route with exactly
130 ms remaining. With 131 ms remaining it admitted the first turn, then
used the updated tile frame to qualify the second. On a different grid,
the tighter window selected a counterclockwise turn into an alternate route.
These are supplied replay timings. No live train speed or dispatch latency
was measured. Scoped whitespace, analyzers, the warnings-as-errors build,
174 focused tests and 4,221 full native tests passed. See
`.local/20261122-choo-turn-budget.trx` and
`.local/20261122-choo-turn-budget-full.trx`.

## Current-client instructions and castle reveal

The Choo-Choo Zoo inspection opened and verified the instructions panel at
the Bastion sigil. The page describes clockwise and counterclockwise tile
turns, a speed toggle, and a castle that appears after the final animal.
The owned visit closed the panel and a separate visual and UI-tree read
verified native Idle at 19:36:50 Eastern. No Play or track input was sent.
See `.local/choo-choo-inspect-live-20261122-193608/`, operation
`82910de243e249188f11b642be35ec13`.

The planner and pickup verifier now accept an unobserved castle during
animal collection. They still require the observed connected track past
the pickup. A separate castle outcome requires a visible castle and full
animal coverage. The synthetic replay collected an animal with no castle,
withheld arrival until it appeared, and then verified arrival on the known
track. The combined Sorcery and Choo replay ran 210 focused tests, and the
full suite passed 4,278 tests. See `.local/choo-sorcery-objectives-focused.trx`
and `.local/choo-sorcery-objectives-full.trx`. Current gameplay pixels,
track-input timing and live pickup still need qualification.

A read-only pass over `ThePhantomZoneWorld-ChooChooZoo.wad` verified the
installed DDS headers for the 512 × 512 background, the 256 × 256 path and
highlighted path atlases, the wizard and castle, the direction arrow, the
speed switch, and the Exit sprite. File names, dimensions and decoded
hashes are in `.local/fairgrounds-current-visual-members-20261122.json`.
These are recognition references. Their on-screen placement and control
readiness still require current gameplay captures.

The local contact sheet `.local/choo-choo-layout-reference-20261122.png`
shows straight and corner tracks, arrow-marked variants, forks, crossings,
and highlighted versions. The ordinary planner currently accepts two-port
track pieces. Fork and crossing art does not establish which exit the
train takes for each entrance. Sample those variants and their occupancy
rules before extending the route planner for them.
