# Maelstrom authoring flow (G11) — one navigable path, draft → gates → qualification

2026-11-24. Rolling G11 slice. DoD (GAME-AGNOSTIC-GAP-AUDIT-01): game library → attach/observe →
record → review/label → draft pack → test on a separate session → inspect results, in-app;
packaging includes the full flow. This doc maps every step to its current surface and records
what is still missing. Packs are data only; no step here grants live authority.

## The flow

| Step | What happens | Surface today | Scope |
| --- | --- | --- | --- |
| 1. Game library | list/open/create draft packs | Maelstrom.exe → Game Pack Workshop; `tools/create_game_pack.py` | offline |
| 2. Attach/observe | verify target identity | native `W101Adapter.Attach` (`Target` + fail-closed `IsTargetCurrent`); Wizwalker observe | live, owner scope |
| 3. Record | bounded session capture | native recording → `session.json` + `events.jsonl` | live, owner scope |
| 4. Review/label | teach states from saved evidence | Workshop review; `tools/replay_session.py` | offline |
| 5. Draft pack | author actions/skills as data | Workshop rule editor; `tools/create_game_pack.py`; schema in `tools/game_packs.py` | offline |
| 6. Test (separate session) | acceptance gates G1–G3 | **`tools/pack_authoring_flow.py check <pack_dir> [--expect expected.json]`** (delegates to `check_core_pack_contract_gates.py`) | offline |
| 7. Inspect results | replay evidence + gate report | Workshop report view; `tools/evaluate_game_pack.py` | offline |
| 8. Live qualification | gate G4 | coordinator-gated bounded run; never automatic | live, owner scope |

Single entry point: `python tools/pack_authoring_flow.py guide | new | check`.
`new` writes an immutable draft version; `check` runs the offline gates and prints the next
step. Neither attaches, captures nor dispatches.

## Packaging state (follow-up for the packaging owner)

- `scripts/build_desktop.ps1` copies an explicit Workshop script set (workshop, game_packs,
  game_data, game_session, evaluate/compare/replay/create, MCP server/client, policy, planner).
- **Gap:** `check_core_pack_contract_gates.py` and `pack_authoring_flow.py` are NOT in that
  list, so the packaged app cannot run step 6 headlessly yet. Add both to the explicit list
  (and their tests stay repo-side). That file is currently another agent's in-progress work;
  this doc records the request instead of editing it.
- Learning scripts / WSL envs remain intentionally unbundled (audit note); the offline flow
  above needs none of them.

## Claim(s)

- `G11_AUTHORING_FLOW_01` (root): `tools/pack_authoring_flow.py`,
  `tools/tests/test_pack_authoring_flow.py`, this doc.