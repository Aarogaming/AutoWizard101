# MaelstromNavigation

Single home for Maelstrom navigation code. This is a **physical** restructure: implementation
files live here, not in `tools/`. The old `tools/<module>.py` paths remain as thin compatibility
shims so existing CLIs, docs and tests keep working without a flag day.

## Layout

- `python/contracts/` — cross-language route/waypoint interchange.
- `python/neutral/` — game-neutral registry adapters, planner and address resolution.
- `python/w101/` — W101 graph decoders, zone routing, connector/clearance geometry and research ingestion.
- `python/research/` — explicitly quarantined research steering/landmark tools, kept non-authoritative.

## Status / boundaries

- Phase 1: Python modules moved; all navigation tests pass except three pre-existing W101 UI
  worker-pin failures present at the worktree's HEAD (unrelated to navigation).
- Phase 2: 33 C# navigation sources (plus `NavigationKnowledge`) and 32 dedicated test files
  moved to `csharp/`. Both `.csproj` files link the new paths; namespaces and callers are
  unchanged. Strict build clean; 4354/4354 committed tests passed once the native FFI DLL was
  placed in the isolated build output.
- Phase 3: 10 Rust navigation modules and 5 test files moved to `rust/`; `#[path]` and `[[test]]`
  links keep crate paths unchanged. `maelstrom-core` tests green; `maelstrom-w101` 17/17 green
  when current main-checkout fixes are temporarily overlaid (HEAD alone has unrelated compile
  errors in combat files, verified pre-existing). VM `DirectionField` stays in `maelstrom_vm.rs`
  because it is inside a larger file; splitting it is a separate bounded task.
- Phase 4: canonical navigation docs moved to `docs/` with one-line redirects at the old paths;
  `docs/INDEX.md` here is the entry point. Historical `docs/coordination/results/` stay in place.
- Nothing here grants movement authority. Candidate routes are offline evidence; the native
  challenger/host and the single input owner remain the admission authority.
- Compatibility shims load the implementation with `importlib` under a distinct module name and
  alias `sys.modules`, so module-level constants remain mutable by their existing tests.

## Follow-up

Run `python -m unittest discover -s tools/tests -p "test_*.py"` from the repository root. When
phases 2–4 land, remove the shims and update docs/CLI references in one coordinated commit.
