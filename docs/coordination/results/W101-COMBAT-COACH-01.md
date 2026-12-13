# Combat coach

The Rust coach consumes a bound planning snapshot and calls the existing combat
turn evaluator. Its output identifies the wizard, encounter, round, observation,
caster, card instance and target. Duplicate enemy names are permitted. Duplicate
subject IDs or seats are ambiguous. Area spells carry an all-enemies target;
their recommendation does not depend on a synthetic pedestal.

An unavailable hand, unavailable card, selected card or expired observation
produces no highlight. The consumer can recheck a suggestion against its current
snapshot before showing it. The recommendation expires after 1.5 seconds, on
turn or observation change, or if the suggested card or target disappears.

## Offline entry point

`maelstrom-replay --combat-coach <turn.json>` prints a versioned JSON result with
a `suggestion` object or `null`. The input has `schema_version: 1`, `now_ms`, a
`CombatTurnEvaluator` configuration and a `snapshot` shaped by the public
`CombatCoachSnapshot` Rust type. Use the same monotonic clock domain for
`now_ms` and `snapshot.context.observed_ms`. An input file is limited to 64 KiB.

## Live binding

The eventual overlay can draw a gold shimmer using the current geometry of the
matching card instance. The action runner can consume the same recommendation
after independent encounter, geometry, input-owner and user-admission checks.
The coach itself supplies neither click geometry nor input authority. The current
Wizard101 reader still needs accepted participants and a qualified round before
the live overlay can name a card for that turn.

The [Team Up observation](W101-LIVE-WAYPOINT-AND-SOLO-PREFLIGHT-01.md) supplied
a seven-card frame to compare against the reader. Neither a qualified round
nor an accepted participant was available for situational advice. Replay uses
explicit, versioned fixture observations to test the recommendation contract.

## Verification

The core and fallback suites passed 360 tests, including four new coach cases.
Rust formatting, Clippy with warnings as errors, and the replay build passed.
The offline CLI produced the expected card and target for the fresh example and
`null` for the expired example. The four focused cases also passed after the
duplicate-subject assertion. Receipts and examples are under
`.local/w101-waypoint-resume-live-5e771af7/` in `coach-rust-tests.txt`,
`coach-rust-focused-final.txt`, and the `coach-example` and `coach-stale-example`
JSON files. No production dependencies were added.
