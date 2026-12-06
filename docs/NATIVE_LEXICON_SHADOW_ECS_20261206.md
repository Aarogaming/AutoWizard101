# PROP-NATIVE-LEXICON-01: Native Lexicon, Preset Shadow-ECS Skeletons, and Dual-Plane Game Adapters (2026-12-06)

## 1. Mission & Design Premise

Porting a game into Maelstrom should not require inventing a bespoke Rust runtime per title, nor flattening rich game hierarchies into a brittle `1:1` string dictionary. Instead, Maelstrom provides a **preset, branching Native Shadow-ECS Skeleton** ("writing a minimal native game model in order to map any external game onto it") paired with **two per-game adapters** that handle the two distinct observation/input planes:

1. **Maelstrom Surface Adapter (`AttachmentPlane::Surface`):** Maps screen-space ROIs (`hud-calib.json`), OCR regions, gauge bars, UIA trees, audio cues, keep-out zones, and OS-level input triggers (`requires_functions` / `skeleton_slots`) onto nodes in the Shadow-ECS tree.
2. **Marionette Process Adapter (`AttachmentPlane::Process`):** Maps read-only process memory chains (`memory-bindings.json`), engine-internal UI window trees (such as Wizard101's `RootWindow` hierarchy), save-world decoders (`minecraft_save.rs`), and binary build-drift checks (`bedrock_build.rs`) onto **those exact same Shadow-ECS skeleton nodes**.

Both planes converge on one deterministic, `no_std`/`alloc`-clean `ShadowEcsWorld` in `crates/maelstrom-core/src/native_lexicon.rs`, speaking one frozen 6-namespace lexicon validated as `LogicalKey` (`crates/maelstrom-core/src/logical_contract.rs`).

---

## 2. Frozen Six-Namespace Native Lexicon

Rather than creating a second ontology alongside `ontology.rs`, `universal_goal.rs`, `ui_transaction.rs`, `tag_db.rs`, and `knowledge_index.rs`, every native label belongs to exactly one canonical namespace and validates as a `LogicalKey`:

| Namespace | Role & Authority Boundary | Existing Module Grounding | Representative Frozen Keys |
| :--- | :--- | :--- | :--- |
| `reality.*` | ECS entity/world marker & value components | `crates/maelstrom-core/src/ontology.rs` | `reality.manifold.zone`, `reality.entity.player`, `reality.entity.npc`, `reality.entity.hostile`, `reality.entity.collectible`, `reality.role.quest_giver`, `reality.role.vendor`, `reality.tier.mob`, `reality.tier.boss`, `reality.affordance.interactable`, `reality.affordance.container`, `reality.affordance.harvestable`, `reality.connector.portal`, `reality.connector.fast_travel`, `reality.hazard.aoe`, `reality.hazard.projectile`, `reality.predicate.in_combat`, `reality.predicate.is_loading`, `reality.predicate.arrived` |
| `ui.*` | Hierarchical UI tree structure & widget state | `crates/maelstrom-core/src/ui_transaction.rs` | `ui.root.viewport`, `ui.layer.hud`, `ui.layer.prompts`, `ui.layer.modals`, `ui.layer.arena`, `ui.widget.bar`, `ui.widget.label`, `ui.widget.button`, `ui.widget.slot`, `ui.widget.grid`, `ui.widget.list`, `ui.widget.prompt`, `ui.state.visible`, `ui.state.focused`, `ui.state.interactive`, `ui.state.keep_out` |
| `obs.*` | Maelstrom `Surface`-plane sensor observations | `crates/maelstrom-core/src/adapter_manifest.rs` | `obs.vital.health_ratio`, `obs.vital.secondary_ratio`, `obs.vital.stamina_ratio`, `obs.ui.prompt_text`, `obs.ui.objective_text`, `obs.ui.score_text`, `obs.ui.modal_open`, `obs.nav.bearing_candidate`, `obs.audio.cue_triggered` |
| `backend.*` | Marionette `Process`/save read-only facts | `crates/maelstrom-core/src/memory_plane.rs` | `backend.vital.health_ratio`, `backend.vital.secondary_ratio`, `backend.spatial.pose3d`, `backend.world.zone_id`, `backend.world.epoch_or_seed`, `backend.combat.phase`, `backend.combat.round`, `backend.ui.window_visible`, `backend.ui.window_rect`, `backend.build.drift_state` |
| `act.*` | Lease-gated intent slots backed by `CapabilityVerb` | `crates/maelstrom-core/src/universal_goal.rs` | `act.navigate.forward`, `act.navigate.backward`, `act.navigate.strafe_left`, `act.navigate.strafe_right`, `act.navigate.jump`, `act.navigate.sprint`, `act.navigate.sneak`, `act.navigate.fast_travel`, `act.manipulate.interact`, `act.manipulate.primary_use`, `act.manipulate.open_inventory`, `act.manipulate.cast_or_catch`, `act.communicate.advance_dialogue`, `act.communicate.dismiss_modal`, `act.secure.evade_or_retreat` |
| `knowledge.*` | Static pack domain properties & relations | `crates/maelstrom-core/src/knowledge_index.rs` | `knowledge.rel.drops_item`, `knowledge.rel.located_in_zone`, `knowledge.rel.requires_tool`, `knowledge.rel.unlocks_quest`, `knowledge.prop.element_or_school`, `knowledge.prop.stack_limit` |

Game-specific identifiers (such as `w101:enemy-variant-924`, `w101:high_loremagus`, or `minecraft:creeper`) are **provenance-tagged archetype keys** (`GameArchetypeId`), never new core primitives.

---

## 3. Preset Branching Shadow-ECS Skeleton (`ShadowEcsWorld`)

Every instantiated workspace starts with two root entities (`/world` and `/ui`) and composes declarative `SkeletonPreset` bundles (`MAX_TREE_DEPTH = 8`, `MAX_ECS_ENTITIES = 512`):

```text
/
├── /world                              [reality.manifold.zone]
│   ├── /world/active_zone              (Spatial3dZone)
│   │   ├── /world/active_zone/player   [reality.entity.player]
│   │   ├── /world/active_zone/occupants
│   │   ├── /world/active_zone/affordances
│   │   ├── /world/active_zone/connectors
│   │   ├── /world/active_zone/hazards
│   │   ├── /world/active_zone/duel_arena           (TurnTacticalArena)
│   │   │   ├── /world/active_zone/duel_arena/allies
│   │   │   └── /world/active_zone/duel_arena/hostiles
│   │   └── /world/active_zone/voxel_focus          (ContinuousSurvivalHotbar)
│   └── /world/arena_2d                 (Reflex2dArena)
│       ├── /world/arena_2d/avatar      [reality.entity.player]
│       └── /world/arena_2d/hazards
└── /ui                                 [ui.root.viewport]
    ├── /ui/hud                         [ui.layer.hud]
    │   ├── /ui/hud/health              (VitalHud)
    │   ├── /ui/hud/secondary           (VitalHud)
    │   ├── /ui/hud/stamina             (VitalHud)
    │   ├── /ui/hud/hotbar              (ContinuousSurvivalHotbar)
    │   ├── /ui/hud/crosshair           (ContinuousSurvivalHotbar)
    │   └── /ui/hud/score               (Reflex2dArena)
    ├── /ui/prompts                     [ui.layer.prompts]
    │   ├── /ui/prompts/interact        (VitalHud)
    │   └── /ui/prompts/objective       (VitalHud)
    ├── /ui/modals                      [ui.layer.modals]
    │   ├── /ui/modals/primary_window   (ModalSlotInventory)
    │   │   ├── /ui/modals/primary_window/tabs
    │   │   └── /ui/modals/primary_window/slot_grid
    │   └── /ui/modals/confirm_dialog   (ModalSlotInventory)
    └── /ui/arena                       [ui.layer.arena]
        ├── /ui/arena/planning_banner   (TurnTacticalArena)
        └── /ui/arena/hand_tray         (TurnTacticalArena)
```

### Bevy-Style Archetype Composition & Queries
- **Branching `ArchetypeBlueprint`:** Spawns an entity under a declared skeleton `parent_path` with a bundle of frozen `NativeLabel` components, typed `LogicalValue` attributes, provenance (`ProvenanceOrigin`, `BindingStatus`), and optional recursive `children` (for example, W101's `RootWindow/SpellbookPage` spawning `DeckTab`, `BackpackTab`, and `QuickSellKeepOut`, or `w101:enemy-variant-924` spawning `reality.entity.hostile + reality.tier.mob + reality.affordance.interactable`).
- **`EcsQuery`:** Deterministic filter over `(with_components, without_components, subtree_prefix, require_confirmed_or_single_plane)` enabling game-neutral planners and safety vetoes to query all active hostiles, interactable prompts, or keep-out buttons without `if game_id == "w101"` branches.

---

## 4. Dual-Plane Adapters & Fail-Closed Reconciliation

Each `games/<slug>/lexicon.json` (`GameLexiconPack`, `schema_version = 1`, `#[serde(deny_unknown_fields)]`) binds both departments independently onto the shared skeleton:

1. **`maelstrom_surface` (`SurfaceAdapterSpec`):**
   - `ui_mounts`: Binds `hud-calib.json` ROIs and `manifest.json` `provides_data` sensors to `/ui/...` skeleton paths with `obs.*` labels, `UiWidgetKind`, and `keep_out` flags.
   - `action_mounts`: Binds `manifest.json` `requires_functions` and `skeleton_slots` to `CapabilityVerb` + `act.*` native labels + target skeleton paths.
2. **`marionette_process` (`ProcessAdapterSpec`):**
   - Declares `ProcessAdapterMode` (`MemoryAndUiTree`, `SaveAndPackageOnly`, or `Unsupported`).
   - `backend_mounts`: Binds read-only process memory keys (`memory-bindings.json`), engine UI window paths (`RootWindow/...`), or save/build facts (`minecraft_save.rs`, `bedrock_build.rs`) to `/world/...` and `/ui/...` skeleton paths with `backend.*` labels and optional numeric `agreement_tolerance`.
   - Mechanically rejects any write/freeze/inject verb (`AGENTS.md` read-only Marionette invariant).
3. **Cross-Plane Reconciliation (`reconcile_planes`):**
   - When both `Surface` and `Process` mounts on a skeleton node have fresh observations within `max_skew_ms`:
     - Within tolerance -> `NodeEpistemicState::Confirmed` (cross-plane verified).
     - Outside tolerance -> `NodeEpistemicState::NeedsRecheck` (blocks mutating actions targeting that subtree).
   - When one plane is active and fresh -> `NodeEpistemicState::SinglePlane(AttachmentPlane)`.
   - Projects directly into `CoreTelemetrySnapshot` (`crates/maelstrom-core/src/tag_db.rs`) and `NormalizedScreenState` (`crates/maelstrom-core/src/ui_transaction.rs`).

---

## 5. Owned Paths & Verification Plan

1. **`crates/maelstrom-core/src/native_lexicon.rs`** (+ registration in `crates/maelstrom-core/src/lib.rs` and `crates/maelstrom-core/src/module_registries.rs`):
   - Frozen lexicon table, `ShadowEcsWorld`, `SkeletonPreset`, `GameLexiconPack`, dual-plane ingestion/reconciliation, `EcsQuery`, `CoreTelemetrySnapshot` + `NormalizedScreenState` projectors, and cross-game parity unit tests (`test_cross_game_w101_and_minecraft_ecs_parity`, `test_dual_plane_disagreement_and_keep_out_fail_closed`).
2. **`games/{w101,minecraft,dodge}/lexicon.json`**:
   - Complete dual-plane (`maelstrom_surface` + `marionette_process`) mappings, UI trees, verb bindings, and branching entity/UI archetypes aligned with each game's `manifest.json`, `hud-calib.json`, and `memory-bindings.json`.
3. **`crates/maelstrom-platform/src/mcp_host.rs`**:
   - Wire `Observe`-tier MCP tool `inspect_shadow_ecs_skeleton` so the Shadow-ECS skeleton and dual-plane adapter mounts are live-inspectable and `native_lexicon` has a non-test caller (`unused_modules.txt` stays at `1`).
4. **`crates/xtask/src/pack_reference_checks.rs` & `crates/xtask/src/runtime_checks.rs`**:
   - Commit-gate cross-file reference checks (`lexicon.json` <-> `manifest.json`, `hud-calib.json`, `memory-bindings.json`) plus full `GameLexiconPack` + `ShadowEcsWorld` instantiation in `cargo xtask verify-packs` / `cargo xtask check`.
5. **Gate & Audit:**
   - Run `cargo test`, `cargo clippy`, `rustfmt --check`, `cargo xtask check`, commit owned files via `git commit`, and verify `cargo xtask gate --head --full` + `cargo xtask gate --audit`.
