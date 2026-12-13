# Waypoint resume parity and combat pip budgets

The native waypoint loop and the reusable Rust planner now require a strictly
newer pose after a focus interruption. Resume discards the pre-pause movement
measurement and arrival streak while retaining the last accepted timestamp,
learned speed and move budget. The shared replay covers stale poses on resume,
fresh arrival confirmation and the remaining move budget.

The native `feedback-result.json` receipt now records the pose read duration,
pose age at validation and planner duration for each accepted pose. These
measurements use the reads already performed by the visit. The next live
waypoint trial can measure where it spends time and verify movement, release
and return to native Idle. The C# host continues to own live dispatch.

The Rust combat evaluator reserves the explicit school-pip cost before
assessing regular-pip capacity. Shadow pips are checked separately. A regression
test gives the evaluator two lethal candidates and confirms it chooses the one
it can afford without spending a pip twice. The evaluator remains a pure
planner. A solo cast still requires a verified live wizard and target, a fresh
round and verified input geometry.

## Verification

- The C# and Rust waypoint tests both passed the shared fixture with 29 cases,
  68 observations and three interruption markers.
- `cargo test -p maelstrom-core --offline -j 2` passed 279 checks. Scoped
  Rust formatting and core Clippy with warnings as errors passed.
- The focused native run passed 153 checks across waypoint parity, focus
  recovery, pose observation and combat. Scoped native whitespace and analyzers
  passed. The full native suite passed 4,482 checks.
- Offline receipts are under `.local/w101-rust-waypoint-resume-01/`, including
  `rust-core-tests.txt`, `native-focused.trx` and `native-full.trx`.
