# SKELETON-LADDER-01: skeleton world, soft-path tags and the decide stage (offline)

Owner: Claude (game-pack skeleton and adapter/card boundary). Offline only: no live input, no build slot beyond the local gate.

## Baseline handed off
- `fdde9624`: every pack mapped onto the skeleton (`docs/PACK_SKELETON_MAP.md`), Minecraft player pose as a memory binding. Local-Gate passed (rust, packs, encoding; full).
- `5168ad34`: the host keeps the selected pack's `ShadowEcsWorld` and projects it into soft-path tags. Local-Gate passed (rust, packs, encoding; full).
  - Changed paths: `crates/maelstrom-core/src/native_lexicon.rs`, `crates/maelstrom-core/src/tag_db.rs`, `crates/maelstrom-core/tests/skeleton_tag_projection_tests.rs`, `crates/maelstrom-platform/src/deck_pipe_server.rs` (only my 7 hunks, committed from a temp index), `games/minecraft/lexicon.json`, `docs/PACK_SKELETON_MAP.md`.
  - Tests: `skeleton_tag_projection_tests` 4/4; platform lib 379 passed, 0 failed, 5 ignored (includes `the_tick_keeps_the_pack_skeleton_and_projects_it_into_tags`); `cargo xtask verify-packs` PASS (3 packs).

## This slice
- `crates/maelstrom-core/src/skeleton_ladder.rs` (new; registered in `lib.rs` and `module_registries.rs`): `SkeletonLadderProgram` scans rungs over soft-path tags and returns `CardRequest`s with fill-ins.
- Tests: `crates/maelstrom-core/tests/skeleton_ladder_tests.rs` 5/5. They show:
  - one program decides for W101 and Minecraft;
  - no reading, or a pause, asks for nothing;
  - a missing fill-in withholds the card;
  - timers and latches persist until reset;
  - programs that write observations or dangle are refused.

## Same commit: collection binding and the ladder's first caller
- `crates/maelstrom-core/src/memory_plane.rs`: `MemoryPlaneProfile.collections` holds `MemoryCollectionSpec` entries. A spec gives the stride, the fields at offsets (numeric or vec3), an optional box check and `ContentNearAnchor` locate. `decode_collection_records` is pure and stops at the first implausible record. Profiles without collections are unchanged (`serde(default)`, skipped when empty).
- `games/minecraft/memory-bindings.json` declares `world.occupants.hitboxes` (Bedrock record layout as pack data). `crates/maelstrom-platform/src/attachment_lifecycle.rs` changes only in a test literal, for the new field.
- `crates/maelstrom-platform/src/mcp_host.rs` adds the Observe tool `scan_skeleton_ladder`, which dry-runs a program over a pack skeleton with supplied readings. This gives `skeleton_ladder` a non-test caller (`unused_modules` ratchet). Pinned tool counts: 91 -> 92 tools, 57 -> 58 at Observe.
- Tests:
  - `pack_memory_bindings_tests` 3/3 (Bedrock-shaped records decode; malformed collections are refused);
  - `scan_skeleton_ladder_decides_over_a_pack_skeleton_under_observe`;
  - platform lib 381 passed. The 1 failure is the shared tree's untracked `deck_pipe_server/tile_goal`, which belongs to another worker and is not in the gate snapshot.

## Next commit: occupant instances from pack data
- `crates/maelstrom-core/src/native_lexicon.rs`:
  - three game-neutral labels: `backend.spatial.aabb_min`, `backend.spatial.aabb_max`, `backend.spatial.velocity3d`;
  - `ProcessAdapterSpec.collection_mounts` (`CollectionMountSpec`), validated: memory mode only, backend labels only, an existing parent path, a `[A-Za-z0-9_]` prefix;
  - `ShadowEcsWorld::sync_collection_instances` replaces a mount's instances from decoded records;
  - `project_path_tags` gives `<parent>#<prefix>.count` and drops instances whose sync is stale.
- `crates/maelstrom-core/src/engine_profiler.rs`: the new field added to one struct literal.
- `games/minecraft/lexicon.json`: collection mount `mc.mem.occupants` puts the entity array on `/world/active_zone/occupants/live-<n>`.
- Tests: `skeleton_tag_projection_tests` 6/6; `native_lexicon` lib 8/8; verify-packs PASS; verify-pack-references PASS; platform lib 381 passed (the 1 failure is `tile_goal`, as above).

## Next commit: skeleton coverage and new-adapter population
- `crates/maelstrom-core/src/skeleton_coverage.rs` (new; registered): `audit` lists declared pack artifacts with no skeleton mount and proposes mounts from donor packs or control names. `apply` adds them as `Candidate`.
- `crates/maelstrom-core/src/native_lexicon.rs`: `GameLexiconPack.deferred_mounts` (reasoned gaps, validated). `engine_profiler.rs` gains the field in one literal.
- `crates/xtask/src/runtime_checks.rs`, `main.rs`: `verify-packs` fails on an open gap. `skeleton-coverage [--write]` prints or applies proposals.
- `games/minecraft/lexicon.json`:
  - `MoveBackward`, `MoveLeft` and `MoveRight` are mounted, as proposed by the tool;
  - `CloseScreen` is mapped by hand to `act.communicate.dismiss_modal`;
  - their verb bindings are added;
  - `world.creatures_on_screen` is deferred with a reason.
- Tests:
  - `skeleton_coverage_tests` 3/3: shipped packs have no open gap; an unseen 3D adapter is filled except an unheard audio cue; stale or blank deferrals are refused;
  - `skeleton_coverage` lib 1/1;
  - verify-packs PASS (3 packs).

## Next commit: knowledge tables (neutral slots 2 to 5)
- `crates/maelstrom-core/src/knowledge_tables.rs` (new; registered): `KnowledgeMountSpec`, `decode_knowledge_table` and `KnowledgeStore`. Static pack facts sit under `/knowledge/...`, outside the 512-entity live skeleton.
- `native_lexicon.rs`:
  - 18 frozen `knowledge.*` labels (topology, cost, position, recipe, affinity, modifier);
  - `GameLexiconPack.knowledge_mounts`;
  - `file` as a deferral kind.
- `skeleton_coverage.rs`: pack data files are audited (`ArtifactKind::File`), and a mount of a missing file is refused. The xtask lists pack files and decodes every mount.
- Packs:
  - W101: 12 knowledge mounts (509 records) and 10 file deferrals;
  - Minecraft: crafting and blocks (49 records) and 13 file deferrals;
  - Dodge: 3 file deferrals.
- Tests:
  - `knowledge_tables_tests` 3/3: every W101 link end is a mounted region; recipes, vec3 positions and affinities decode; Minecraft ids are sanitized; malformed tables are refused;
  - `skeleton_coverage_tests` 4/4: a dropped mount reopens its file;
  - verify-packs PASS (W101 30 artifacts: 20 mounted, 10 deferred; Minecraft 32: 18 and 14; Dodge 9: 6 and 3).

## Next commit: activities (neutral slot 6)
- `crates/maelstrom-core/src/activities.rs` (new; registered): `ActivityMountSpec` has two neutral shapes (`kernel_specs`, `phase_recipes`). `decode_activities`, `ActivityStore`, `ActivityRecord::limit_params` and `unbound_steps` work on them.
- `native_lexicon.rs` gains `activity_mounts`. `skeleton_coverage.rs` counts activity sources as mounted files. `knowledge_tables.rs` shares its file-name and id helpers. The xtask decodes activity mounts and refuses unbound steps.
- Packs:
  - W101 mounts `activity_catalog.json` (17);
  - Minecraft mounts `farming.json` (2);
  - `place-and-reacquire.json` stays deferred on its missing `TurnCamera` binding.
- Tests:
  - `activities_tests` 3/3;
  - `skeleton_coverage_tests` 4/4 and `knowledge_tables_tests` 3/3;
  - verify-packs PASS (W101 21 of 30 mounted, Minecraft 19 of 32, Dodge 6 of 9; the rest deferred with reasons).

## Next commit: minigame and session-select presets, policy tags (neutral slots 7 and 10)
- Slot 7: `native_lexicon.rs` gains the `minigame_panel` and `session_select` presets, two layer labels and the `roi` deferral kind. `skeleton_coverage.rs` audits every `hud-calib.json` region through a new `PackListing` input. W101 adds two session mounts, five minigame archetypes and three backpack buttons.
- Slot 10: `policy_tables.rs` (new; registered) and `LadderContact::CompareTags` in `ladder_logic.rs`. The exhaustive matches in `executive_state.rs`, `plc_watchdog_supervisor.rs`, `steward_provider.rs` (grounds both tags) and the two IDE painters gain the new arm. W101 mounts three policies.
- Tests: `policy_tables_tests` 3/3, `skeleton_coverage_tests` 5/5, ladder, tag-projection, activities and knowledge suites pass. verify-packs PASS (W101 50 of 60 mounted, Minecraft 24 of 39, Dodge 6 of 9; the rest deferred with reasons).

## Next commit: function conditions (neutral slot 8)
- `crates/maelstrom-core/src/function_conditions.rs` (new; registered): `ConditionMountSpec`, `decode_conditions`, `FunctionConditions::{admissible, cleared}` and `virtual_key` (Win32 `VK_*` names).
- `native_lexicon.rs` gains `condition_mounts` and the text `.present` tag. Coverage counts condition sources as mounted files, and the xtask decodes every condition mount.
- W101 mounts `primitives.json`; its deferral is gone.
- Tests: `function_conditions_tests` 3/3; `skeleton_tag_projection_tests` 6/6, with the Dodge score test updated to the `.present` rule. verify-packs PASS (W101 51 of 60 mounted).

## Next commit: resource pools and arena counters (neutral slot 9, skeleton side)
- `native_lexicon.rs`: five `obs.*` labels, the `resource_pools` preset and two arena nodes. Minecraft mounts `hud.armor` and `hud.xpBar`, W101 mounts `spellbook.archmasteryStrip`, and their deferrals are gone.
- Tests: `skeleton_coverage_tests` 6/6. verify-packs PASS (W101 52 of 60 mounted, Minecraft 26 of 39, Dodge 6 of 9).
- Still open: the `data_service.rs` fields, which need `TYPED-INVENTORY-OBS-01` released. `nav.fast_travel_ready`, `obs.ui.minigame_open` and `target.*` have no reader yet.

## Next commit: build specs, intents and lore keys
- Three earlier deferral reasons were wrong. `pack-tables.json` holds no decisions: it is the `.mpck` digest list, so coverage now skips it as pack metadata (`PACK_META_FILES`). W101's `intents.json` is boss lore keys, not intent routing.
- `activities.rs`: `build_specs` and `intents` shapes, and `""` as the whole-document pointer. `knowledge_tables.rs`: an `a+b` expression, and a mount that maps two expressions to one label is refused (it used to overwrite silently).
- Packs: every pack mounts `build-specs.json`; Minecraft and Dodge mount `intents.json` as activities; W101 mounts its lore keys under `/knowledge/bosses/lore_keys`.
- Tests: `activities_tests` 4/4, `knowledge_tables_tests` 4/4, `skeleton_coverage_tests` 6/6, `pack_e2e_integration` 1/1. verify-packs PASS (W101 54 of 59 mounted, Minecraft 28 of 38, Dodge 8 of 9).

## Next commit: rung library, first W101 decision moved (vitals recovery)
- `crates/maelstrom-core/src/rung_library.rs` (new; registered) with `programs/vitals_recovery.json`. `policy_tables.rs` gains `policy_tags_from_json` for an adapter that embeds its own pack file.
- `crates/maelstrom-w101/src/vitals_recovery_manager.rs`: the 0.25 / 0.10 / 1200 ms defaults are gone. `Default` reads `games/w101/vitals_policy.json`, which W101 also mounts as `/policy/vitals` and lists in `pack-tables.json`.
- Tests: `rung_library_tests` 2/2 (the program fires below the pack floor, not at it, and never on a missing reading), `policy_tables_tests` 3/3, W101 `vitals_recovery` 5/5 and `combat_farming` 7/7, platform `mpck` 5/5. verify-packs PASS, with W101 running `vitals_recovery`.
- Not run live: no host scans rungs yet (the `deck_pipe_server.rs` handback).

## Next commit: counter coil, silver-chest retries moved
- `ladder_logic.rs`: `LadderCoil::Ctu` and `LadderCoil::Res`. `skeleton_ladder.rs` treats both as program-owned writes, and the two IDE painters draw them.
- `rung_library.rs`: `{domain}` templates (`is_template`, `instantiate`) and `programs/retry_lockout.json`. `native_lexicon.rs`: `obs.activity.failed` and `obs.activity.succeeded`. The xtask reports template instances per policy domain.
- W101: `pet_and_chest_catalog.json` `silver_chest_policy` becomes `max_retries` and `cooldown_ms` (300000); `SilverChestPolicy::default()` reads it (cap 0 if it fails to parse).

## Next commit: gardening, bazaar and fishing move
- `rung_library.rs`: named template parameters (`placeholders`, `instantiate(id, params)`), `RungProgramUse`; programs `resource_reserve` and `resource_cap`. `native_lexicon.rs`: `rung_programs` field, `obs.res.amount`, `energy` and `currency` pools. `policy_tables.rs`: mount `rename`, `PackPolicy`.
- xtask: builds every declared program and fails on unmet inputs.
- W101: `rung_programs` (5 uses), fishing policy mount, renames; `fishing_catalog.json` gains `fishing_policy`; gardening, bazaar and fishing defaults read the pack (`pack_policy_defaults_tests.rs`).

## Next commit: combat thresholds move
- `games/w101/combat_policy.json` (in `pack-tables.json`), mounted as `/policy/combat` and `/policy/autopilot` with renames onto `exit_health_ratio`, `ready_health_ratio`, `ready_secondary_ratio`.
- Library programs `vitals_exit` and `vitals_ready`; W101 runs them for `combat` and `autopilot`.
- `combat_turn_evaluator.rs` (`PACK_COMBAT_POLICY`, `CombatHealthPolicy`), `combat_session_orchestrator.rs` flee floor and `quest_combat_autopilot.rs` defaults read the pack (`combat_policy_defaults_tests.rs`).

## Next commit: sidecar decisions and remaining floors move
- Library programs `turn_priority`, `goal_count_exit`, `stage_ready`, `evade_lane`; labels `obs.hazard.lane_offset`, `obs.affordance.stage`.
- Packs: W101 `activity_policy.json`, `combat_policy.json` heal and AoE keys, `vitals_policy.json` `progression_policy`; Minecraft `redstone_policy.json`; program uses in all three lexicons.
- `autonomous_game_engine.rs` and `progression_supervisor.rs` defaults read the pack.
- Card router: lexicon `card_bindings` map every program coil to a manifest function or a reason (`card_router.rs`, checked by verify-packs, routed by the soak harness). W101 binds 1 of 16, Minecraft 1 of 2, Dodge 2 of 3; `rung_library::unfed_inputs` lists inputs with no live source. Readiness written up in `docs/MARIONETTE_BACKEND_20261206.md`.
- W101 sensors and inputs: `res.energy_amount`, `res.gold_amount`, `combat.pips` and `minigame.round_result` as `adapter_hook` sensors; seven `Provisional` skeleton slots (`FleeDuel`, `CastSpellCard`, `UsePotion`, `SkipPetSnack`, `PlayPetDance`, `PlaySilverChest`, `CastGardenSpell`) with action mounts. W101 binds 12 of 16 coils (bazaar stays unbound: `keep_out`). Round results became one signed label, `obs.activity.result`. Nothing new is dispatchable in Play until Calibrate verifies it.
- Retired: `w101_combat_scorer.wat`, `w101_gardening_adapter.wat`, `w101_minigame_adapter.wat`, `mc_redstone_adapter.wat`, `dodge_lane_adapter.wat`. `soak_harness.rs` runs the packs' rung programs (report field `program_decisions`, cartridge pins the program JSON); `wasm_adapter.rs`, `pure_rust_host_e2e.rs` and `studio_shell.rs` tests use an inline module or `w101_fetch_quest_planner.wat`.
- Not edited: `docs/ROADMAP.md` row O1.3 still lists the retired files (the file has another worker's uncommitted changes).

## Overlap recorded (not edited by this slice)
- `crates/maelstrom-platform/src/deck_pipe_server.rs` and `crates/maelstrom-platform/src/safe_input_actuator.rs` are under `MC-OBSERVED-RESUME-01` (codex, active). The host-side scan and the card executor wait for that handback.
- `crates/maelstrom-core/src/data_service.rs` is under `TYPED-INVENTORY-OBS-01`. Its W101-named fields (`docs/PACK_SKELETON_MAP.md` §6.5) stay as they are until then.
- `crates/maelstrom-core/tests/module_accountability.rs` fails in the shared working tree only. The cause is another worker's untracked `deck_pipe_server/operator_notice` module, which has no REGISTRY. Gate snapshots exclude it.
