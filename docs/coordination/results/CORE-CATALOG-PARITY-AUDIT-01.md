# G12 — Capability/fact catalog parity audit (rolling)

2026-11-23. Under `CORE-CAPABILITY-02` (planned). Audit: do the three exposure layers —
native, MCP, and the facts catalog — expose the same capability/fact IDs, or do some go
unregistered? All evidence offline.

## Current state (2026-11-23)
- **MCP catalog** (`tools/maelstrom_mcp_server.py` — `TOOL_CLASSES`, ported as POLICY by my
  import ②): **24 tools** → `Counter({'ReadOnlyInspection': 14, 'BoundedProposal': 6,
  'Verification': 4})`. **No Mutation class** (default-deny gate `handle_tool_call` — "No
  current tool is classed mutation").
- **Native side** (`JobFactCatalog`, `MaelstromCli`, `StandardJobCards`): native fact
  definitions live in `ProjectMaelstrom/ProjectMaelstrom/Utilities/JobFactCatalog.cs`
  (`JobFactDefinition(Id, Kind, Unit, Producer, …)`) + `StandardJobCards`. The W101 exposure
  is via `W101FactsStore`/`W101FactDefinition`; MCP publishes via the pipes + a bounded read
  set.
- **Web layer**: `tools/wizard101_hub.py` (Python automation lease).

## Gaps found (rolling register, refine as new reads land)
| # | Finding | Evidence | Recommendation |
| --- | --- | --- | --- |
| P1 | MCP class set is minimal (Inspection/Proposal/Verification); no Mutation anywhere (expected — migration path is `allow_mutation` default-deny). | `Counter({...})` above; `TOOL_CLASSES` | Continue with BoundedProposal for new proposal-class tools (they fit); consider Migration class. |
| P2 | Native `JobFactCatalog.All` count unknown — spot-check vs MCP 14-in-Inspection catalog. | `JobFactCatalog.cs:11` | Diff native fact IDs vs the MCP fact IDs; add missing native facts. |
| P3 | "Each unavailable fact names its producer" (CORE-CAPABILITY-02 acceptance) — spot-check `W101FactsStore` reason fields. | `W101FactsStore.cs` | Add/verify producer names on unavailable facts. |
| P4 | MCP catalog vs native asymmetry on read-only: MCP `ReadOnlyInspection` (14) vs native facts (W101Facts*); ensure both use the same IDs. | — | Name-ID diff pass (offline). |

## P2 diff (native vs MCP) — findings (live, this pass)
- **Native facts** (`JobFactCatalog.All`, job-style IDs): `interactionPrompt`, `dialogue`, `menu`,
  `nativeIdle`, `quest.objective/action/area/target`, `health(.max/.percent)`, `mana(.max/.percent)`,
  `energy(.max/.percent)`, `potions(.max/.percent)`, `gold.current`, `wizard.level`, `inventory`,
  `inventory.capacity/full`, `area`, `quest.type/id`, … (~30 facts), with **producers named**
  (`w101.ui-tree`, `w101.quest-intent`, `w101.resources`, `w101.inventory`, `unavailable` when
  unavailable — the CORE-CAPABILITY-02 acceptance invariant holds in this slice).
- **MCP tools** (`TOOL_CLASSES`, 24): 14 ReadOnlyInspection + 6 BoundedProposal + 4 Verification.
- **Gaps found:** (a) native fact IDs use `nativeIdle`/`quest.*`; MCP exposes ops (observe/connect)
  rather than the same fact IDs — a real parity asymmetry (someone must map them); (b) native facts
  like `quest.id` are listed Available=false with producer "unavailable" — consistent with the
  invariant; (c) MCP has no Mutation class by design (my import ② default-deny).

## Next (rolling)
- P4 diff of MCP tool IDs vs native fact IDs (write a small script; open once as G12-P4).
- Then G6 (reaction-latency harness start).

## Rolling — continue: items
1. G12 parity diff (P2).
2. G6 reaction-latency harness start.
3. G7: KnowledgeDb usage via `W101KnowledgeProvider` facts.
