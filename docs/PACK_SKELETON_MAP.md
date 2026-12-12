# Game packs mapped onto the skeleton

Dated 2026-12-10. This covers what each game pack (`games/<id>/`) supplies, which skeleton slot it lands in by soft path, who reads it today, and what is missing. Rules from the owner:
- Packs are data only, the nervous system. The program keeps the muscles: game-neutral cards and the actuator.
- Decisions are ladder rungs over tags filled by the data service.
- A skeleton change applies to every adapter: Minecraft, W101 and Dodge.

## 1. The skeleton today

| Part | Where | What it holds |
|---|---|---|
| Shadow-ECS presets | `maelstrom-core/src/native_lexicon.rs` `instantiate_preset` | One block per preset:<br>• `vital_hud`: `/ui/hud/{health,secondary,stamina}`, `/ui/prompts/{interact,objective}`<br>• `modal_slot_inventory`: `/ui/modals/primary_window/{tabs,slot_grid}`, `/ui/modals/confirm_dialog`<br>• `spatial_3d_zone`: `/world/active_zone/{player,occupants,affordances,connectors,hazards}`<br>• `turn_tactical_arena`: `/world/active_zone/duel_arena/{allies,hostiles}`, `/ui/arena/*`<br>• `continuous_survival_hotbar`: `/ui/hud/{hotbar,crosshair}`, `/world/active_zone/voxel_focus`<br>• `reflex_2d_arena`: `/world/arena_2d/{avatar,hazards}`, `/ui/hud/score` |
| Labels | `FROZEN_NATIVE_LEXICON` | `reality.*` 29, `ui.*` 16, `obs.*` 10, `backend.*` 14, `act.*` 17, `knowledge.prop/rel` 19 |
| Pack overlay | `games/<id>/lexicon.json` (`GameLexiconPack`) | Five sections:<br>• `ui_mounts`: a sensor onto a `/ui/*` path<br>• `action_mounts`: an `act.*` verb onto a binding, aimed at a path<br>• `backend_mounts`: a Marionette channel (`memory_binding`, `engine_ui_tree`, `save_artifact`, `package_build`) onto a path<br>• `archetypes`: codex entries under `/world/active_zone/occupants`<br>• `verb_bindings` |
| Bindings | `manifest.json` (`AdapterManifest`) | `provides_data` (sensors), `requires_functions` (keys and buttons), `skeleton_slots` |
| Memory | `memory-bindings.json` (`memory_plane::MemoryPlaneProfile`) | Build-pinned, read-only pointer chains. Lexicon backend mounts name them by key. |
| Tags | `tag_db.rs` `TagDatabase` | Flat names:<br>• `sys.{health_pct,mana_pct,in_combat,is_loading,is_focused,in_dialogue,interact_prompt,...}`<br>• `nav.{hazard_count,arrived}`<br>• `cmd.{pause,flee,heal_potion,evasive_retreat}` |
| Rungs | `ladder_logic.rs` | `LadderRung`: XIC / XIO / Compare contacts, OTE / OTL / OTU / TON coils, `scan_cycle_3_phase` |
| Data service | `data_service.rs`, `data_server.rs` | Topics Context, Knowledge, Intent, Resources, Actions, Governance |

## 2. Minecraft (`games/minecraft/`)

| File | Kind | Reader today | Skeleton slot | Status |
|---|---|---|---|---|
| `manifest.json` | sensors, bindings, slots | `AdapterManifest` | `provides_data` feeds `/ui/hud/*`; `world.creatures_on_screen` feeds the tick's target tracker (`c6b22895`); `requires_functions` holds act bindings | lands. Every control is mounted (`MoveBackward`, `MoveLeft`, `MoveRight` proposed by `cargo xtask skeleton-coverage`; `CloseScreen` mapped by hand to `act.communicate.dismiss_modal`). `world.creatures_on_screen` is deferred in `deferred_mounts` until a vision collection mount exists. `Attack` is still Candidate. |
| `lexicon.json` | overlay and 131 codex archetypes | `ShadowEcsWorld::from_pack` | presets `vital_hud`, `spatial_3d_zone`, `modal_slot_inventory`, `continuous_survival_hotbar`; archetypes under `/world/active_zone/occupants` | lands. Mode is now `memory_and_ui_tree`. Spawn point moved to `/world/active_zone`, since it is not the player's pose. |
| `memory-bindings.json` (new) | pointer chain | `memory_plane` | `world.player.pose_xyz` → `/world/active_zone/player` `backend.spatial.pose3d` | lands as Candidate. Pinned to the build it was found on (`5c4e9500…`); reads eye height (feet + 1.62). |
| `entities.json` | codex (131 entities) | `bedrock_codex`, `knowledge_db`, host | `knowledge.prop.*` / `knowledge.rel.*` on archetypes | lands |
| `hud-calib.json`, `calib.json`, `position-font*.json` | layouts and calibration | `adapter_sensors`, `position_hud` | ROIs of `/ui/hud/*`; HUD position reader | lands |
| `decks.json`, `build-specs.json`, `intents.json`, `curriculum.json`, `pack-tables.json` | procedures, goals, curriculum | `mpck_tools`, `universal_goal`, `calibration_runner` | deck leaves → `requires_functions`; build specs → goals | lands, but build-spec predicates are not tags |
| `blocks.json`, `crafting.json`, `farming.json` | facts (block properties, recipes, crop cycles) | **none** | `/knowledge/recipes` and block properties | missing reader and missing neutral slot |
| `world_observations.json` | read-only save observations | **none** | `/world/active_zone` facts | missing reader |
| `place-and-reacquire.json` | card fill-in (steps, goal mask) | **none** | card instance | missing reader |
| live entity list (memory, `mem-scan entities`) | per-mob position, size, velocity | host-private `entity_array` | instances under `/world/active_zone/occupants` | missing. It needs a neutral collection binding (below). |
| health search (`mem-scan values`) | stat address discovery | host-private `mem_values` | `knowledge.prop.health_max` check; live health on occupant instances | missing |

## 3. W101 (`games/w101/`)

From the 2026-12-10 survey:
- Bindings, layouts and the overlay land: `manifest`, `lexicon`, `memory-bindings`, `calib`, `decks`, `build-specs`. HUD sections for fishing, silver chest, pet games, fairgrounds, garden and character select have no skeleton node.
- The knowledge catalogs are published by the data service as raw blobs that nothing parses: `world_topology`, `quest_anchors`, `combat_knowledge`, `activity_catalog`, `fishing_catalog`, `gardening_and_bazaar_catalog`, `pet_and_chest_catalog`. `maelstrom-w101` runs on Rust copies of the same tables instead (`W101GamePack::canonical`, `default_map_router`, `LoreKeySource::for_schools`, the boss list in `combat_knowledge_pack.rs`).
- `primitives.json`, `intents.json`, `navigation-destinations.json`, `pet_talents.json` and `cards/*.json` are only digested or used in tests.
- The sidecars (`*.wat`) held decisions (heal, AoE, exit, quest planning); all but the fetch-quest planner are now rung templates (section 7 step 6), and their `.wat` files are deleted.

## 4. Dodge (`games/dodge/`)

The preset is `reflex_2d_arena`. It has one UI mount (`/ui/hud/score`) and four `act.navigate.*` mounts onto `/world/arena_2d/avatar`, with no Marionette backend (`unsupported`). It lands as is and is the smallest test of any neutral slot added below.

## 5. Neutral slots the skeleton lacks

Every adapter fills these by soft path. W101 / Minecraft / Dodge examples:
1. **Occupant instances:** live children of `/world/active_zone/occupants` (and `/world/arena_2d/hazards`), each pointing at an archetype and carrying pose, size, velocity and health. The memory plane needs a game-neutral **collection binding** (a record array found by stride and record shape, or by a pointer chain). Today a binding reads one value. **Schema built:** `memory_plane::MemoryCollectionSpec` (stride, named fields, box check, located by content near an anchor binding) and `decode_collection_records`. Minecraft declares `world.occupants.hitboxes`. The lexicon's `marionette_process.collection_mounts` hangs one instance per record at `/world/active_zone/occupants/live-<n>`, with box and velocity under the new `backend.spatial.aabb_min|aabb_max|velocity3d` labels (`ShadowEcsWorld::sync_collection_instances`). Instances project as tags with `occupants#live.count` and leave when their sync goes stale. Still open: the host feeding it from the pack instead of the platform's hard-coded `BEDROCK_HITBOX_STRIDE`, in `deck_pipe_server.rs` (claimed). W101 and Dodge declare no collection mount yet. W101 entity list / Bedrock hitbox array / Dodge hazards from vision.
2. **`/knowledge/topology/{regions,links,anchors}`:** W101 worlds, quest anchors and map router / dimensions, portals, waypoints / one arena. **Built:** W101 mounts its 140 zones, 151 links, 35 anchors, 34 quest anchors and 18 portals (`knowledge_mounts`, `crate::knowledge_tables`). Every link end resolves to a mounted region. The map router (`activity_catalog.json`) waits for `/activities`.
3. **`/knowledge/abilities`:** spells / items and enchants / none. **Built for W101:** fishing (31) and gardening (14) spells, with cost and school. The combat spell list itself is not a pack file yet.
4. **`/knowledge/recipes`:** W101 crafting and garden / `crafting.json`, `farming.json` / none. **Built:** W101 crafting recipes (produces, consumes, station, cooldown) and Minecraft crafting (23, category only: the save does not record ingredients). Minecraft blocks (26) sit at `/knowledge/blocks`. `farming.json` holds procedure phases, so it is deferred to `/activities`.
5. **`/knowledge/affinity_matrix`** and **`/knowledge/modifiers`:** schools and pet talents / damage types and enchants. **Built for W101:** 13 school affinities (attacker, defender, multiplier), 62 spell rules and 8 pet talents. Boss cheats are not mounted: their triggers are nested enums with no neutral label yet.
6. **`/activities/<id>`:** card fill-ins (enter, select, exit, cooldown, max failures). Absorbs `cards/*.json` and `place-and-reacquire.json`. **Built** (`crate::activities`, lexicon `activity_mounts`):
   - W101's 17 kernel activities (`activity_catalog.json`, the shape of `maelstrom_vm::ActivitySpec`) and Minecraft's 2 farming procedures decode into one `ActivityRecord`, with kernel, wrapper fill-ins, steps, limits and text conditions.
   - Limits become card fill-ins (`limit.cooldown_ms`, ...), and unset limits stay absent.
   - The pack check refuses any step that names a capability the manifest does not declare. So `place-and-reacquire.json` stays deferred until a `TurnCamera` binding exists.
   - Two more shapes: `build_specs` (every pack's `build-specs.json`: phases flatten into steps, phase and acceptance predicates become postconditions, and a spec failing `BuildSpec::validate` is refused) and `intents` (Minecraft's and Dodge's one-step `intents.json`). W101's `intents.json` is boss lore-key knowledge, so it mounts at `/knowledge/bosses/lore_keys` with a new `a+b` field expression that joins two columns holding one relation.
   - `pack-tables.json` is pack metadata (the `.mpck` digest list), not game data, so the coverage audit skips it.
   - Still open: W101 `cards/*.json` are routine settings (destination, travel mode), not activities, and the map router waits for `/knowledge/topology` routing. The host runs none of this yet: the card executor waits for the `deck_pipe_server.rs` handback.
7. **`/ui/minigame/*`** and **`/ui/session_select/slots`**. **Built:**
   - Two presets: `minigame_panel` (`/ui/minigame`: `board`, `prompt_banner`, `reward_area`, `exit`) and `session_select` (`/ui/session_select`: `slots`, `confirm`).
   - W101 mounts its character list and Play button on `session_select`. Pet games, silver chest, fairgrounds, fishing and garden panels are archetypes under `/ui/minigame`, spawned when that panel opens. The snack-feed, quick-sell and bazaar-sell buttons are keep-out, since they spend items.
   - Every calibrated region in `hud-calib.json` is now a coverage artifact (`roi:<section.key>`): it reaches a `ui_mount` or archetype `roi_ref`, or is deferred with a reason. Minecraft armor and XP bars and two W101 regions wait for `res.*` pools (item 9).
8. **Preconditions and effects on `requires_functions`**, written as tag paths (from `primitives.json`). **Built** (`crate::function_conditions`, lexicon `condition_mounts`):
   - Each primitive binds to the manifest function with the same key. Its `requires` flags become `Xic`/`Xio` contacts and its `expectChanged` flags become effect tags, through a pack map from game flag to skeleton tag.
   - A non-empty text reading now also gives `<path>#<label>.present` = 1, so "a prompt is showing" is a tag.
   - A flag with no mapped tag keeps the press inadmissible. W101 maps only `interactionPrompt`; `loading`, `menu`, `dialogue` and `nativeIdle` wait for readers. Keys the manifest does not declare (C, Home, End) stay knowledge only.
9. **Neutral tags:** `arena.round` and `arena.action_points` (replacing W101 `combat.round` / `combat.pips`), `sys.stamina_pct`, `res.*` pools, `nav.fast_travel_ready`, `obs.ui.minigame_open`, `target.*`.
   - **Built, skeleton side:** the `turn_tactical_arena` preset gains `/ui/arena/round_counter` and `/ui/arena/action_points` (labels `obs.arena.round`, `obs.arena.action_points`). A new `resource_pools` preset gives `/ui/hud/resources/{defence,progression,special}` (`obs.res.*_ratio`). Minecraft mounts its armor and XP bars there and W101 its archmastery strip, so no calibrated region in any pack is deferred now. W101 has no calibrated region for its round or pips yet, so the arena nodes stay unmounted.
   - `sys.stamina_pct` is `/ui/hud/stamina#obs.vital.stamina_ratio`, which already exists.
   - **Still open:** the `data_service.rs` W101 fields (claimed under `TYPED-INVENTORY-OBS-01`). `nav.fast_travel_ready`, `obs.ui.minigame_open` and `target.*` have no reader to mount yet: the target tracker does not feed the skeleton (section 6 item 1), and nothing reports when a minigame panel opens.
10. **`/policy/<domain>` thresholds** as tags that rungs compare against. **Built** (`crate::policy_tables`, lexicon `policy_mounts`):
    - A policy object's numeric and boolean leaves become `/policy/<domain>#<key>` tags; a `keys` list keeps runtime counters out.
    - The ladder gains `LadderContact::CompareTags`, which compares one tag with another and fires only when both are present.
    - W101 mounts its gardening, bazaar and silver-chest policies. Nothing feeds these tags into the host scan yet (the same `deck_pipe_server.rs` handback as item 6).

## 6. Runtime gaps between the skeleton and the loop

1. **Persistent world: done.** The host keeps the selected pack's `ShadowEcsWorld` across ticks and fills its Surface mounts from each tick's sensor readings (`RustJobDeckHost::step_skeleton`). Memory-binding mounts and the target tracker do not feed it yet.
2. **Path-to-tag bridge: done.** `ShadowEcsWorld::project_path_tags` turns every fresh reading and numeric property into a soft-path tag, `<path>#<label>` (for example `/ui/hud/health#obs.vital.health_ratio`, or `/world/active_zone/player#backend.spatial.pose3d.x`). `TagDatabase::sync_skeleton_tags` replaces them each tick in a host-owned table. A reading older than 2 s drops out, and an absent skeleton tag satisfies no Compare and no XIO, so rungs never act on missing data.
3. **Rungs are never scanned live.** Rungs run only on dry-run or watchdog commands. The scanner exists now: `skeleton_ladder::SkeletonLadderProgram` reads soft-path tags and returns card requests with fill-ins. Calling it from the tick waits for the `deck_pipe_server.rs` handback.
4. **A coil cannot call a card.** Coils write f64 tags. `card_stack` `ReadyToActuate` has no consumer. `LeafIntent` has no hold step.
5. **Game names in core.** `data_service.rs` W101 fields and defaults, `ontology::resolve_world_hub`, `folio.rs` W101 theming, `client_preflight` W101 sections, `primitives.rs` hard-coded VK_W / VK_X. `CREATURE_SIGHT_PROVIDER` names a background model ("superflat"), which is data, so it should be a pack-declared parameter.

## 7. Order of work

1. Persistent `ShadowEcsWorld` per selected pack. It is filled each tick from the mounts that already exist: sensors, memory bindings, the tracker.
2. Path-to-tag projection into a host-owned `TagDatabase`, with soft-path tag names.
3. A rung store loaded from the skeleton and scanned every tick (`scan_cycle_3_phase`).
4. Coil outputs call cards. The card executor turns fill-ins (from tags) into `LeafStep`s, which the existing actuator sends.
5. Neutral slots from section 5, starting with occupant instances (collection binding), filled by all three packs.
6. Move W101 decisions (vitals recovery, combat thresholds, sidecars, policies) into rungs, and delete the Rust copies of pack tables. **Started:**
   - `crate::rung_library` holds game-neutral programs (`crates/maelstrom-core/programs/*.json`), written against skeleton tags and `/policy/<domain>` thresholds. `verify-packs` reports which programs each pack can feed.
   - First move: vitals recovery. `vitals_recovery` compares health and secondary readings against `/policy/vitals#min_safe_*_ratio`. W101's floors and cooldown now live in `games/w101/vitals_policy.json`, and `VitalsRecoveryConfig` reads that file instead of repeating the numbers (zero floors, so no automatic press, if it ever fails to parse).
   - Second move: silver-chest retries. The ladder gains `CTU` (rising-edge count) and `RES` coils. The `retry_lockout` template (`{domain}` filled from a pack policy domain) counts failures on `/ui/minigame#obs.activity.failed`, locks out at `/policy/<domain>#max_retries`, unlocks after `#cooldown_ms`, and clears on `obs.activity.succeeded`. W101's `silver_chest_policy` is now `max_retries` plus `cooldown_ms` (the stored runtime counter is gone), and `SilverChestPolicy::default()` reads it. Nothing reports activity failure or success yet, so the counter only moves once a reader mounts those labels.
   - Third move: gardening, bazaar and fishing. Templates take named parameters (`{domain}`, `{pool}`) and a pack lists the programs it runs in `lexicon.json` `rung_programs`; the pack check builds each one and fails if the pack cannot feed its inputs. `resource_reserve` (spend only at or above `/policy/<domain>#min_reserve`) and `resource_cap` (gather or sell only below `#max_cap`) read `/ui/hud/resources/<pool>#obs.res.amount`; the skeleton gains `energy` and `currency` amount pools. A policy mount's `rename` maps the pack's own keys (`min_energy_reserve`, `max_gold_cap`) onto those neutral keys. W101 runs reserve for gardening and fishing (energy) and bazaar (gold), and cap for bazaar. `GardeningPolicy`, `BazaarPolicy` and the fishing energy floor now read their pack files through `policy_tables::PackPolicy` (fishing gains `fishing_policy` in `fishing_catalog.json`); a file that fails to parse spends and automates nothing. No reader fills the energy or gold amounts yet, so these programs stay silent until one does.
   - Fourth move: combat. `games/w101/combat_policy.json` holds `combat_policy` (flee 0.15, emergency 0.20, pressured 0.40 at incoming pressure 6) and `autopilot_policy` (health 0.60, mana 0.30, mob buffer 15, cantrip distance 150, side-activity energy 0.85), all carried over from the Rust defaults and unqualified. `CombatTurnEvaluator` gains `health_policy` (`CombatHealthPolicy`), and the flee floor and `AutopilotPolicy` defaults read the same file; a file that fails to parse heals every wounded wizard, flees below full health and disables detours, chests and side activities. Two neutral templates take the decisions skeleton tags can feed: `vitals_exit` (health at or under `/policy/<domain>#exit_health_ratio`, a 0 floor disables it) runs for `combat`, and `vitals_ready` (health and secondary at or above `#ready_health_ratio` and `#ready_secondary_ratio`) runs for `autopilot`. The pressure check uses the evaluator's own threat estimate and the distance and energy gates have no skeleton reading, so only their numbers move.
   - Fifth move: sidecars. Each sidecar's decision is now a library template fed by pack policy: `turn_priority` (heal under `#heal_health_ratio`, area move at `#aoe_action_points` on `/ui/arena/action_points`, else the basic move) replaces `w101_combat_scorer`; `resource_reserve` with domain `garden_sweep` (45 energy) replaces `w101_gardening_adapter`; `goal_count_exit` (count rounds won with `CTU`, leave at `#target_count`) replaces `w101_minigame_adapter`; `stage_ready` on `/world/active_zone/affordances#obs.affordance.stage` replaces `mc_redstone_adapter`; `evade_lane` on `/world/arena_2d/hazards#obs.hazard.lane_offset` replaces `dodge_lane_adapter`. The numbers moved to `combat_policy.json`, `activity_policy.json` and Minecraft's `redstone_policy.json`. Those five `.wat` files are deleted: the soak harness's closed-loop simulation now drives its mock W101, Minecraft and Dodge activities through these pack-declared programs, and the WASM host's tests use an inline module or the fetch-quest planner. `w101_fetch_quest_planner` stays as it is: its gates are host safety checks (process, window, focus, takeover) and quest strings, not tag thresholds.
   - Sixth move: card routing. A program coil (`card.fishing.spend`) reaches an input only through the pack's lexicon `card_bindings`: a manifest function, or `unbound` with the reason (`crates/maelstrom-core/src/card_router.rs`). The pack check requires an entry for every coil, and the soak harness routes through it instead of a hard-coded card map.
   - Also moved: `AutonomousEngineConfig` vitals floors read `vitals_policy`, and `ProgressionConfig` reads a new `progression_policy` there, which also runs `vitals_ready` for `progression`.
   - Left: the Rust copies of pack tables (for example `combat_knowledge_pack.rs` building the data in `combat_knowledge.json`).

## 8. Populating a new adapter (automated)

Every pack artifact must reach the skeleton or be deferred with a reason. `cargo xtask verify-packs`, which the gate runs, fails otherwise. The artifacts are:
- sensors: `provides_data`;
- controls: `requires_functions` and `control_binding` slots;
- memory bindings and collections: `memory-bindings.json`.

`crates/maelstrom-core/src/skeleton_coverage.rs` finds the gaps and proposes mounts from what the other packs already mapped:
- **Donor packs.** A sensor, control, binding or collection with the same id keeps the donor's label, widget and verb. The donor's path is used only if the new skeleton has it. A control's target comes from the pack's own mount with the same verb first.
- **Control names.** A control whose words contain every word of exactly one frozen `act.*` leaf gets that label. For example, `MoveBackward` gets `act.navigate.backward`.
- **No guess otherwise.** The gap stays open until someone mounts it or lists it in `lexicon.json` `deferred_mounts` with a reason. A deferral for something mounted or undeclared is refused, so the list cannot go stale.

For a new game:
1. Write `manifest.json`, and `memory-bindings.json` if it has one. `engine_profiler` gives the presets and mode. `bedrock_codex` and `entity_codex` give the archetypes.
2. Run `cargo xtask skeleton-coverage --write`. Proposed mounts are added to `lexicon.json` as `Candidate`. Only the order of `collection_mounts` and of sorted maps is normalized.
3. Review the diff. Mount or defer what is left, then run `cargo xtask verify-packs`.

`crates/maelstrom-core/tests/skeleton_coverage_tests.rs` runs this on an unseen 3D game. Its empty skeleton gets every mount from the shipped packs except an audio cue that no pack hears, which stays open. Each adapter added teaches the next one. Neutral slots that are not artifacts yet (section 5, items 2 to 10) need their schema first.

### 8.1 Fact files

The pack's other data files are artifacts too (`file:<name>`). A `knowledge_mounts` entry mounts one under `/knowledge/<domain>/...` by naming three things:
- the records array, as a JSON pointer;
- the id fields;
- which field goes to which frozen `knowledge.*` label.

Field expressions are `a.b`, `list[].name` and `x,y,z`. The xtask decodes every mount into one `KnowledgeStore` per pack. A missing array, a missing id or a duplicate id fails the pack check.

These facts are kept in a store instead of skeleton nodes. W101 alone has 509 records, and the live skeleton is capped at 512 entities and projected every tick. Facts are looked up, not ticked.

Files that are not facts are deferred with the reader that uses them today: calibration, ROI layouts, decks and fonts. Goals and intents mount as activities (section 5 item 6). File proposals are never automated, because a file's record shape belongs to the game.

## 9. Universal names (`names.json`)

Every game thing gets one game-neutral name, written from broad to narrow:
`subject[@host]`, each part `class.term[.term...]`. For example, W101's Bazaar is
`service.auction@building.auctionhouse`: the auction service at the auction-house building. The
first segment of each part is one of the frozen classes in
`crates/maelstrom-core/src/universal_name.rs` (`world`, `zone`, `building`, `room`, `station`,
`service`, `activity`, `character`, `creature`, `player`, `item`, `currency`, `screen`). Later
terms are free. When two things share their terms, the narrowest term names the instance
(`zone.hub.commons@world.wizard_city`).

A pack's `names.json` binds each name to a knowledge record that the pack already mounts. Game
names come from that record and are not copied: its display name, its aliases and its id all
resolve to the universal name. "Bazaar", "The Bazaar" and the client path
`WC_OldeTown_AuctionHouse` all reach `service.auction@building.auctionhouse`. A shorthand that two
names share is ambiguous and resolves to nothing. A prefix selects a branch:
`service.auction` finds every auction service in any game.

`cargo xtask skeleton-coverage` builds every pack's name book and fails on a binding to a record
that no mount loads. W101 has four names so far.

Minecraft maps differently. It has no fixed places, so its names stand for kinds: any village, the
Nether. A village you find is an observation of `zone.village`, not a pack record.
`bedrock_codex::compile_into_workspace` compiles `games/minecraft/places.json` read-only from the
installed game:

- dimensions from `en_US.lang` (`dimension.dimensionName0-2`);
- the 17 locatable structures from its `feature.*` names;
- each biome's dimension from that biome's tags in the stacked `biomes.brarchive` packs.

A biome without exactly one dimension tag gets no dimension rather than a guess. Minecraft's
`names.json` names the three dimensions and the 17 structures. For example, "Netherworld" resolves to
`world.nether` and "Ancient City" to `zone.ancient_city`.

