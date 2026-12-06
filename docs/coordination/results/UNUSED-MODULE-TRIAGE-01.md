# UNUSED-MODULE-TRIAGE-01 — putting unused modules to use

Owner request, 2026-12-05. Offline only. Not registered in `claims.json` (coordinator-owned).
Triage is from module headers, public items and a few call searches, not a full review of each
module. The list itself comes from a source-text scan.

## Wired

| Module | Now used by |
|---|---|
| `core::classic_ml` | Skeleton autofill mines repeated action pairs from a demonstration trace; the onboard report carries them as candidates. Overlapping repeats were counted twice; fixed. The v1 patch format is unchanged. |
| `fallback::wad_reader` | `maelstrom-replay --list-wad <archive> [substring]` lists archive entries, read-only. Counts and lengths larger than the file are now refused. Tested on a synthetic archive only. |

`classic_ml`'s bandit and macro distillation still have no caller.

## Still listed (30)

| Group | Modules | What is missing |
|---|---|---|
| Others' uncommitted work | `trace_context`, `keybind_import`, `session_lifecycle`, `telemetry_oracle`, `menu_vlm`, `audio_reflex`, `optical_flow` | Wait for their owners. |
| Library with no consumer: no crate under `crates/` names `maelstrom_navigation::` | `ffi`, `location`, `planner`, `prompt`, `world`, `core_waypoint_feedback` | A host that depends on the crate, or retirement. `ffi` serves foreign callers; none was found or searched for outside `crates/`. |
| No input source | `card_instance_tracker`, `encounter_reactions`, `rubric_frame`, `combat_fusion`, `pane_signature` | Something must produce their observations on a running path; the likely hosts are in files under other claims. |
| No caller that needs it | `interaction_policy` (no adapter launcher found), `causal_dag` (no edge source), `simd_hdc` (its type is used inside `core`, which cannot depend on `reflex`) | A design decision. |
| Infrastructure without a transport decision | `binary_bus`, `ipc_bus`, `kinetic_bus`, `pack_store`, `reflex_coordinator`, `audio_capture` | Adopt or retire; not wiring. `audio_capture` is a diagnostic probe. |
| Held back on purpose | `gameplay_pause_clock` | Its header keeps it unexported until reviewed. |
| Retirement candidates | `bazaar_bot`, `pet_dance` | `bazaar_bot`'s image search is a stub returning a fixed point, so it should not be wired. W101 has its own bazaar orchestrator; whether `pet_dance` is duplicated was not checked. |

## Evidence

Clean detached worktree at `3a93ceb0` plus this change: `cargo test --workspace --locked` 1459
passed, 0 failed, 2 ignored; `maelstrom-platform` lib with `w101-builtin` 255 passed, 1 ignored;
`cargo xtask check` passed. No live run and no real game archive was opened.
