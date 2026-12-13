# W101-UITREE-FACTS-RUST-01 — Rust provider for the W101 UI-tree facts the pack's sensors declare

| Field | Value |
| --- | --- |
| Parent workstream | `W101-COMBAT` (pips), `W101-ENERGY` (energy), `W101-DANCE` (round result) |
| Task status | Proposed for Codex by Claude, 2026-12-11, at the owner's request ("hand it off to codex"); unclaimed until coordinator acknowledgment |
| Owner | Codex |
| Mode | Offline implementation and tests first; any live read needs the owner's current authorization |
| Depends on | `91fb4ade` (sensors declared), Codex's in-progress `ResidentRungs` in `deck_pipe_server.rs` |

Read [the collaboration contract](../EXTERNAL_AGENT_GUIDE.md) and root AGENTS.md.
This brief does not itself authorize live reads, hooks on an unreviewed build, or input.

## Outcome and existing inputs

W101's manifest (`games/w101/manifest.json`, commit `91fb4ade`) declares four
`adapter_hook` sensors that every W101 rung program now depends on:

| Sensor | `provider_id` | Skeleton tag it feeds |
| --- | --- | --- |
| `res.energy_amount` | `w101.ui_tree.energy` | `/ui/hud/resources/energy#obs.res.amount` |
| `res.gold_amount` | `w101.ui_tree.gold.current` | `/ui/hud/resources/currency#obs.res.amount` |
| `combat.pips` | `w101.ui_tree.combat.pips` | `/ui/arena/action_points#obs.arena.action_points` |
| `minigame.round_result` | `w101.ui_tree.minigame.round_result` | `/ui/minigame#obs.activity.result` (+1 won, -1 lost, 0 between rounds) |

No Rust code produces any of them. `crates/maelstrom-platform/src/adapter_sensors.rs`
reads no `adapter_hook` provider except `entity_sight.superflat` (special-cased in
`deck_pipe_server.rs`), and the deck host only lists `energy` / `gold.current` by name in
`BRIDGE_FACT_IDS`. Until a provider exists the four tags are absent, so the rungs that read
them (resource reserves, turn priority, retry lockout, goal count) never fire. That is
fail-closed, but it means W101 cannot act on them.

The reading logic exists only in the retiring Python tools. Port it; do not call them:
- `tools/w101_bg_facts.py`: the `energy` / `gold.current` fact producer.
- `tools/w101_ui_tree.py`: root scope, per-build profiles (`profile_for`), `textEnergy` /
  `resourceGlobes` / `resourcePotions` resource context, combat context (`COMBAT_PLANNING`,
  `SpellSelection/Hand`, `COMBAT_BUTTONS`), dance entry context (`PetGameTracks`).
- `tools/w101_combat_reader.py` and `docs/coordination/drafts/combat-layout-12fe6958/`: pips.
  The live record calls the pip state unqualified
  (`docs/coordination/results/W101-LIVE-BATTLE-VISIT-01.md`).
- Rust building blocks already present: `scoped_hook.rs` (verified install/restore of the
  root hook), `client_probe.rs` / `data_server.rs` (`w101.ui_tree_root` region),
  `client_build.rs` (build pin).

The round result has **no** reader anywhere, in Python or Rust: the pet orchestrator assumes a
round was won when it finishes playing the arrows. That sensor needs a new observation
(a PetGameTracks window, or a recorded frame cue) before it can be produced.

## Proposed file ownership

New: a Rust provider module in `crates/maelstrom-platform/src/` (e.g. `w101_ui_tree_facts.rs`),
its tests and fixtures, and `docs/coordination/results/W101-UITREE-FACTS-RUST-01.md`.
Integration points are Codex-owned already: `adapter_sensors.rs` (resolving `adapter_hook`
providers generically, by `provider_id`, not by game name), `deck_pipe_server.rs`
(feeding the readings into `step_skeleton`), `data_server.rs`.
The pack files (`games/w101/manifest.json`, `lexicon.json`) and `crates/maelstrom-core`
card router / rung library are Claude's; ask before changing their shape.

## Scope and non-goals

- Read-only client reads through the existing scoped hook, gated by the pinned build.
  Build `12fe6958` is owner-accepted but not reviewed: no hook or read on it unless the
  owner authorizes it for this task.
- The provider returns typed facts with a timestamp and source; a stale, unreadable or
  out-of-range value is absent, never a default or a last value.
- `adapter_hook` resolution stays game-neutral: a provider registry keyed by `provider_id`.
- No input, no dispatch, no writes beyond the existing hook's verified install/restore.
- Not in scope: the click and planner executors for the Provisional slots (`FleeDuel`,
  `CastSpellCard`, `UsePotion`, `SkipPetSnack`, `PlayPetDance`, `PlaySilverChest`,
  `CastGardenSpell`). They are a separate gap: the leaf executor has no "click a UI control"
  or "click a region" intent yet.

## Acceptance and checks

- Recorded or synthetic UI-tree snapshots produce each fact, and malformed, stale and
  missing-node snapshots produce absence.
- With a provider registered, `step_skeleton` projects the four tags, and the W101
  `ResidentRungs` routed scan changes as expected (e.g. energy below `/policy/fishing#min_reserve`
  drops `card.fishing.spend`).
- `cargo xtask verify-packs` still passes; `cargo test -p maelstrom-platform` for the new module;
  full gate before handing back.
- Live: only under the owner's current authorization, Observe tier, recorded in
  `LIVE_QUALIFICATION_RECORD.md`. An offline pass is not a live qualification.

## Status return

Use the return fields in the collaboration guide: changed paths, checks, evidence limits,
and confirmation that no hook, process handle or desktop control remains active.
