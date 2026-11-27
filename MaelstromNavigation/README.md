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

- Phase 1 (this tree): Python modules moved; all navigation tests pass except three pre-existing
  W101 UI worker-pin failures present at the worktree's HEAD (unrelated to navigation).
- Phases 2–4 (C#, Rust, docs) are not part of this phase. C# and Rust implementations remain in
  their existing projects until their own claimed phases; this tree is the target location.
- Nothing here grants movement authority. Candidate routes are offline evidence; the native
  challenger/host and the single input owner remain the admission authority.
- Compatibility shims load the implementation with `importlib` under a distinct module name and
  alias `sys.modules`, so module-level constants remain mutable by their existing tests.

## Follow-up

Run `python -m unittest discover -s tools/tests -p "test_*.py"` from the repository root. When
phases 2–4 land, remove the shims and update docs/CLI references in one coordinated commit.
