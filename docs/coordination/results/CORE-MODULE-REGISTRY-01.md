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
`crates/maelstrom-platform/tests/unused_modules.txt`. None has been wired yet.

Evidence: clean detached worktree at `04630c7d` plus this change: `cargo xtask check` passed;
`maelstrom-platform` lib with `w101-builtin` 252 passed, 1 ignored; `data_server` without the
feature 11 passed; `maelstrom-core` `data_service` 18 passed. The commit gate then passed. No live
run.

## For Codex

The isolated navigation provider binding (`mc-registry-7bbf6a84`, `data_server.rs`) is not in this
tree. It overlaps this registry in purpose and its file has now changed on the branch, so the
combined candidate needs a rebase. It was read, not edited.
