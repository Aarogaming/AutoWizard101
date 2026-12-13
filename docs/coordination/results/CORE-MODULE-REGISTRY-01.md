# CORE-MODULE-REGISTRY-01 — master module registry in the data service

Owner request, 2026-12-05: every module has its own registry and calls, stacked into the data
service. Offline only. Not registered in `claims.json` (coordinator-owned).

## Delivered

- First landed, at the owner's direction: `591c43fe` (TYPED-INVENTORY-OBS-01) and `abe34e18`
  (FIXED-GAME-CARD-01). Their claims still read active.
- `data_service::registry`: per-module registries, the master registry, call resolution.
- 14 modules registered (data service registry, 12 W101 modules, the W101 stack); 245 listed as
  unregistered.
- Usage and limits: `docs/MODULE_REGISTRY.md`.

## Evidence

Clean detached worktree at `abe34e18` plus this task's code: `cargo xtask check` passed;
`maelstrom-core` lib 258 and accountability 2 passed; `maelstrom-w101` lib 256 passed;
`maelstrom-platform` lib with `w101-builtin` 250 passed, 1 ignored; `data_server` without the
feature 9 passed. No live run.

## Uniform contract (`90e0a4b6`)

Every module without its own `REGISTRY` now gets a discovered entry from
`maelstrom-platform/build.rs`. These state only what source text shows and claim no behaviour.
33 modules that nothing appears to use are listed in
`crates/maelstrom-platform/tests/unused_modules.txt`. None had been wired at that commit.

Evidence: clean detached worktree at `04630c7d` plus this change: `cargo xtask check` passed;
`maelstrom-platform` lib with `w101-builtin` 252 passed, 1 ignored; `data_server` without the
feature 11 passed; `maelstrom-core` `data_service` 18 passed. The commit gate then passed. No live
run.

## First wiring

`calibration` now gates onboard attach: Play is refused when the target window's client area is
under 800x600 or unreadable, leaving 32 listed modules. The 800x600 floor is the one the module
carried over from the C# calibrator. Clean detached worktree: `maelstrom-platform` lib with
`w101-builtin` 253 passed, 1 ignored. No live run.

## First call path

`w101.combat.turn-evaluate` is called through `MasterRegistry::call` from the combat session
orchestrator; see `docs/MODULE_REGISTRY.md`. Clean detached worktree: `maelstrom-core` lib 259,
`maelstrom-w101` lib 257, accountability 2, `maelstrom-platform` lib with `w101-builtin` 255 passed
and 1 ignored; `cargo xtask check` passed. No live run.

## Host wiring and more call paths

Owner request, 2026-12-05. Five more typed calls and the platform runner handing the data service's
registry to the engine; see `docs/MODULE_REGISTRY.md`. A refused or stopped duel now releases a
held button; the combat subsystem's `stop` and the farming loop's `stop` returned no release
before. Clean detached worktree at `437fdbe9` plus this change: `maelstrom-core` lib 260,
`maelstrom-w101` lib 259, `maelstrom-platform` lib with `w101-builtin` 256 passed and 1 ignored;
`cargo xtask check` passed. No live run.

## For Codex

`platform_runner.rs` is in your active `SOFTPATH-HOST-DISPATCH-01` claim; the owner directed this
wiring after being told. The file had no uncommitted changes. `data_service.rs`, under
`TYPED-INVENTORY-OBS-01`, gained one export. Rebase isolated copies of both.

The isolated navigation provider binding (`mc-registry-7bbf6a84`, `data_server.rs`) is not in this
tree. It overlaps this registry in purpose and its file has now changed on the branch, so the
combined candidate needs a rebase. It was read, not edited.

## Remaining W101 calls and bulk declarations

Owner request, 2026-12-05. `w101.housing.planting` and `w101.housing.castle-magic` are typed; the
engine routes castle magic through the registry and stops it on refusal. Modules that had only a
discovered entry gained a `REGISTRY` where the file had no other agent's uncommitted changes; they
were authored from headers and public signatures. 93 stay listed in `unregistered_modules.txt`
(reasons in `docs/MODULE_REGISTRY.md`). The data server stacks the core and platform lists, and
`build.rs` no longer counts a declaration or a stack as use.

Clean detached worktree at `0fca285b` plus this change: `cargo test --workspace --locked` 1463
passed, 2 ignored; `maelstrom-platform` lib with `w101-builtin` 256 passed, 1 ignored;
`cargo xtask check` passed. `cargo check -p maelstrom-core --no-default-features` fails both with
and without this change. No live run.

## For Codex (bulk declarations)

Declaration-only edits reached files in active claims, including `deck_pipe_server.rs`
(`MC-OBSERVED-RESUME-01`), `platform_runner.rs` (`SOFTPATH-HOST-DISPATCH-01`) and `data_server.rs`
(`TYPED-INVENTORY-OBS-01`, which also gained the two new stacks). Rebase isolated copies.

## Offline inspection callers

Owner request, 2026-12-05. `maelstrom-platform::offline_inspect` calls five modules nothing used,
through the registry: `--track-hand`, `--solve-causal`, `--frame-digest [--against]` and
`--check-adapter` on `maelstrom-runner`. They read saved files only. They give an operator these
answers; no live pipeline consumes them. 25 modules stay in `unused_modules.txt`. Of those, some
need a caller in a file with uncommitted changes, some are transports or live-actuation parts with
no consumer, and bridge welding and corridor queries wait for an owner rundown.

Clean detached worktree at `4171b6fd` plus this change: `cargo test --workspace --locked` 1465
passed, 2 ignored; `maelstrom-platform` lib with `w101-builtin` 258 passed, 1 ignored;
`cargo xtask check` passed; `--check-adapter` and `--solve-causal` smoke-run. No live run.

For Codex: `runner_main.rs` and platform `lib.rs` are in the active
`CORE-MC-ADAPTER-SEPARATION-01` claim; each gained a small addition. Rebase isolated copies.

## Two more offline callers

`--fuse-hand` (`combat_fusion`) and `--pet-dance` (`pet_dance`) join the inspection commands; both
need `w101-builtin`. A saved snapshot beside a saved frame reports host and pixel conflicts without
resolving them; a saved dance round replays to proposals that are never dispatched. 23 modules stay
in `unused_modules.txt`; the remaining ones have the reasons given above. No live run.

## Declarations for the formerly held modules

The owner directed that the other agents' stalled work be landed. 46 files that differed from HEAD
only in formatting were committed first (`75d02478`); 40 more modules then gained a `REGISTRY`,
written from headers and signatures like the earlier ones. The undeclared list is 51: `lib` and
binary files, `maelstrom-ide`, `xtask`, `runner_main`, two stubs, `gameplay_pause_clock`,
`resident_observations` and files still being edited. No live run.
