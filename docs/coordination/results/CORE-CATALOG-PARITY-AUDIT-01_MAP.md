# G12 — Native↔MCP ID mapping (implementation + rolling follow-ups)

2026-11-23. Rolling task (implementation of the `check_catalog_parity.py` diff). DoD (CORE-CAPABILITY-02):
"UI/CLI/MCP expose the same IDs/options/availability; each unavailable fact names its producer."

> **DRAFT, corrected 2026-11-24 (pass 155).** The earlier text of this section mislabeled the MCP-only list as "Native-only", listed a
> tool name that does not exist (`get_w101_facts`; the real tool is `maelstrom_get_w101_facts`) and listed one tool twice. The
> premise of the diff is also weaker than the text claimed; see "What the diff does and does not show".

## Live parity diff (from `tools/check_catalog_parity.py`)
- **native_count = 29**, **mcp_count = 24**, **shared names = 0**. Both counts reproduce (29 `JobFactDefinition` entries in
  `JobFactCatalog.cs`, 24 entries in `TOOL_CLASSES` in `tools/maelstrom_mcp_server.py`).
- MCP-only (24, all of them, as printed by the tool): `compile_macro_demonstration`, `evaluate_combat_damage`, `get_w101_policy_state`,
  `list_game_workspaces`, `maelstrom_check_observation_progress`, `maelstrom_connect_observation_target`, `maelstrom_deal_job_card`,
  `maelstrom_deck_command`, `maelstrom_disconnect_observation_target`, `maelstrom_get_alias_register`, `maelstrom_get_capability_catalog`,
  `maelstrom_get_session_telemetry`, `maelstrom_get_w101_facts`, `maelstrom_inspect_routine_deck`, `maelstrom_list_target_windows`,
  `maelstrom_observe_connected_target`, `maelstrom_propose_anchor_actuation`, `maelstrom_propose_bazaar_action`,
  `maelstrom_read_circuit_bus`, `maelstrom_read_circuit_snapshot`, `maelstrom_step_deck_loop`, `plan_combat_turn`,
  `solve_potion_motion_grid`, `validate_routine_graph`.
- Native-only (29): every native fact ID below, since no MCP tool name equals a fact ID.

## What the diff does and does not show
- It compares two different kinds of identifier: native **fact IDs** (`health`, `quest.id`, ...) and MCP **tool names** (operations such as
  `plan_combat_turn`). Zero shared names is therefore expected and says nothing about parity; it does not show that the catalogs are
  "independent", and it does not show that tool names are something the fact catalog "should mirror".
- A real parity check would compare the fact IDs the MCP `maelstrom_get_w101_facts` tool returns (it forwards to the native owner's
  `facts` call, `tools/maelstrom_mcp_server.py` line 836) against `JobFactCatalog`. The tool does not do that, and no such comparison has been run.
- Native fact IDs (29, the canonical native vocabulary): `area, dialogue, energy, energy.max,
  energy.percent, gold.current, health, health.max, health.percent, interactionPrompt, inventory,
  inventory.capacity, inventory.full, mana, mana.max, mana.percent, menu, nativeIdle,
  navigation.arrived, potions, potions.max, potions.percent, quest.action, quest.area, quest.id,
  quest.objective, quest.target, quest.type, wizard.level`.

## Implementation direction (rolling, NOT done yet)
1. Add a native mirror list: for each native fact ID, the MCP name(s) that expose the same
   capability (e.g. `health` ↔ `maelstrom_observe_connected_target` + `maelstrom_get_w101_facts`),
   or a new native fact ID if none exists (add + tests).
2. Add the MCP tools/facts that have no native mirror (e.g. circuit snapshot/bus, bazaar, anchor actuation).
3. `JobFactDefinition.Producer` audit: every Available=false fact must name its producer.
   **Not true today** (checked 2026-11-24): five facts have `ProducerAvailable = false` and `Producer = "unavailable"`, which names no
   producer: `inventory`, `area`, `quest.type`, `quest.id`, `navigation.arrived`. `tools/check_catalog_parity.py` does not check this.
4. Keep names stable: producers must not regenerate IDs from display names (GAME_KNOWLEDGE_DATABASE.md).

## Claim(s)
- `CORE-CATALOG-PARITY-TOOLS-01` owns the diff tool. Add new claims for the mapping implementation
  and new fact additions.

## Rolling
- Next: start the mapping mirror table (edit `JobFactCatalog.cs` to add missing native IDs for MCP-exposed names).
