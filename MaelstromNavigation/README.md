# MaelstromNavigation

One Rust core for navigation, with thin language bridges. The Rust crate is canonical; C# and
Python files under `bridge/` exist only so established callers keep working. No live input,
client access or qualification happens here.

## Flat layout

- `Cargo.toml`, `src/lib.rs` — `maelstrom-navigation` crate, a workspace member.
- `src/geometry.rs` — one `Waypoint`/`Route`/evidence-grade contract (replaces C#, Rust and three
  Python point/route shapes).
- `src/influence.rs` — one `DirectionField` and moving-hazard influence source (replaces the
  C#/Rust direction-field twins).
- `src/steering.rs` — one bounded pure-pursuit step with a single corridor speed clamp.
- `src/arrival.rs` — one typed, two-observation arrival gate.
- `src/planner.rs` — zone BFS, route legs and connector choice with evidence grading.
- `src/world.rs`, `src/qualification.rs`, `src/location.rs`, `src/prompt.rs` — saved-candidate
  influences, build-gated connector qualification, zone+pose location join and exact-match arrival
  prompts, all fail-closed and caller-supplied.
- `tests/unified.rs`, `tests/world.rs`, `tests/qualification.rs`, `tests/location.rs`,
  `tests/prompt.rs` — 14 contract tests over the new core.
- `rust/core_*.rs`, `rust/w101_*.rs`, `rust/tests/` — legacy Rust modules retained for their
  existing crates via `#[path]` links; now flat, no per-crate subdirectories.
- `bridge/python/` — flattened Python implementations; `tools/*.py` are importlib shims.
- `bridge/csharp/` — flattened C# sources; `bridge/csharp/tests/` are the dedicated tests. Both
  `.csproj` files link these paths; namespaces and callers are unchanged.
- `docs/` — canonical navigation documents; old `docs/` paths are one-line redirects.

## Boundaries

All inputs are candidate evidence supplied by the caller. This crate sends no input, opens no
client handle and never claims a live outcome. Live qualification remains with the owner-scoped
handoff; packaging and shared-checkout integration remain with the coordinator.

## Verification recorded in the branch

- `cargo test -p maelstrom-navigation --offline`: 6/6.
- `cargo test -p maelstrom-core --offline`: all test groups green after the flatten.
- C# `-warnaserror` build: 0 warnings/0 errors; 4354/4354 tests green.
- Python navigation/layout tests green; three pre-existing W101 UI worker-pin failures remain at
  the base commit and are unrelated to this work.
