# CLAUDE-REGISTRY-ALIGN-01 — pack caller and provider references

Owner: Claude. Assigned directly by the repository owner on 2026-12-05 ("review the codex
conversations locally, and pick up on the end to end registry/caller alignment"). The coordinator may
register this in `claims.json`; this brief does not edit that file.

## Lane

Offline, read-only. Not in this lane: the DataService registry gate and binding persistence
(Codex, still outside this checkout at the time of writing), `data_server.rs`, `runner_main.rs`,
core pack types, and the pack JSON under `games/`.

## Owned paths

- `crates/xtask/src/pack_reference_checks.rs`, `crates/xtask/pack_external_cards.txt`
- `crates/xtask/src/main.rs`, `crates/xtask/src/gate.rs` (registration of this check)
- `games/w101/manifest.json` (removing the three undefined card names, by owner direction)
- this brief

## Result

`cargo xtask verify-pack-references`, in `cargo xtask check` and, as the `packs` check, in the commit
gate for changes under `games/`, to the card register or to the C# card folder. It covers compliance
gate 1 of Codex's runtime map of commit `971472c4`, for pack files only: 3 packs, 46 references.

| Map finding | What the files say |
| --- | --- |
| `mc.craft_recipe` -> `OpenInventory` unresolved | declared as a `Candidate` skeleton slot; reported as unverified |
| `deck.dodge_start` -> `StartRound` unresolved | the same |
| six dependent-card rows outside the deck index | `travel`, `autopilot`, `interact`, `fishing` are named in C#; `crown-guard` was defined nowhere |
| not in the map (skeleton slots) | `w101.spellbook` and `w101.fetch_quest` were defined nowhere |

The owner directed on 2026-12-05 that the three undefined names be deleted as prototyping leftovers;
they are gone from `games/w101/manifest.json` and the register.

Not covered: provider replacement tests, revision and provenance pinning, runtime receipts (gates
2 to 5), observation providers Minecraft does not declare, and references outside `games/`.
