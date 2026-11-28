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
  `tests/prompt.rs`, `tests/corpus.rs`, `tests/ffi.rs` — contract, saved-corpus and C ABI tests
  over the new core.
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

## Verification

Run the current checks from the repository root:

```powershell
cargo test --workspace --offline
dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -warnaserror
python -m unittest discover -s tools/tests
python tools/local_gate.py --only board,claims,response,encoding
```

The Rust suite includes the flat-core contracts, saved waypoint corpus, C ABI, and the linked
legacy Rust tests. The C# project links `bridge/csharp/tests/`; the Python suite includes
layout and navigation bridge tests via `tools/` shims. Exact pass counts are intentionally not
pinned here: run the commands against the current checkout and record results in the active
workstream evidence instead.
