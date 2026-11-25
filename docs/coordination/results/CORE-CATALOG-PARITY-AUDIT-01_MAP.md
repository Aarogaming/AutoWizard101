# G12 — Native↔MCP ID mapping (implementation + rolling follow-ups)

2026-11-23. Rolling task (implementation of the `check_catalog_parity.py` diff). DoD (CORE-CAPABILITY-02):
"UI/CLI/MCP expose the same IDs/options/availability; each unavailable fact names its producer."

## Live parity diff (from `tools/check_catalog_parity.py`)
- **native_count = 29**, **mcp_count = 24**, **shared names = 0** (the two catalogs are independent).
- Native-only (29) — names currently exposed only by MCP, i.e. these are the **MCP names the
  native JobFactCatalog should mirror** (start here): `get_w101_facts`, `maelstrom_get_session_telemetry`,
  `maelstrom_connect_observation_target`/`observe_connected_target`/`disconnect_observation_target`,
  `maelstrom_list_target_windows`, `maelstrom_deal_job_card`/`step_deck_loop`/`deck_command`/
  `maelstrom_inspect_routine_deck`, `maelstrom_get_capability_catalog`, `maelstrom_read_circuit_snapshot`/`bus`,
  `maelstrom_propose_bazaar_action`/`anchor_actuation`, `maelstrom_check_observation_progress`,
  `maelstrom_get_w101_facts` + `list_game_workspaces`, `get_w101_policy_state`, `validate_routine_graph`,
  `plan_combat_turn`, `solve_potion_motion_grid`, `evaluate_combat_damage`, `compile_macro_demonstration`.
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
3. `JobFactDefinition.Producer` audit: every Available=false fact must name its producer
   (already true in `JobFactCatalog.cs` — spot-check with `tools/check_catalog_parity.py` output).
4. Keep names stable: producers must not regenerate IDs from display names (GAME_KNOWLEDGE_DATABASE.md).

## Claim(s)
- `CORE-CATALOG-PARITY-TOOLS-01` owns the diff tool. Add new claims for the mapping implementation
  and new fact additions.

## Rolling
- Next: start the mapping mirror table (edit `JobFactCatalog.cs` to add missing native IDs for MCP-exposed names).
