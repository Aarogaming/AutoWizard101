# From primitives to loops: audit and plan (2026-11-25)

Owner request: start with primitives operable from the CLI, then chain and scale them into larger interlocking loops, without hard-coding each
behaviour. This document audits what exists (three read-only audits of the code, 2026-11-25) and proposes the order. It is a plan, not an
implementation; nothing here is built yet.

## 1. What exists

| Layer | What it is today | Data or code | Live? |
| --- | --- | --- | --- |
| **Primitive actions** | `ModuleAction(ActionId, Kind, Key, DurationMs, ControlId)` (`Utilities/Modules/OperationModule.cs:6`); about 11 distinct primitives (ESC wake/menu/close, verified Idle click, C/END/HOME, X interact, W move, A/D turn, Space dialogue) declared as static fields or inline in each feature's C#. `ValidateActions` allows only `keyboard-pulse` and `verified-control-click`, 1-150 ms, max 32. | Code, scattered, no catalog | Yes, inside each feature |
| **Ownership and receipts** | `OperationScheduler` (one sequential worker, durable receipts), `OperationRequest/Receipt`, `GameInputLease`, `W101ControlScope` (countdown, focus, takeover). | Code (deliberately: trusted delegates only) | Yes |
| **Observation** | Module observation = UI-tree states (`nativeIdle`, `menu`, `dialogue`, `interactionPrompt`, quest objective) paired with a fresh frame + OCR scene; facts catalog `JobFactCatalog.cs` (~25 facts). Scene names (`NativeIdle`, `MenuObserved`, ...) are computed per feature. | Code | Yes |
| **CLI** | 29 commands (`MaelstromCli.cs:33`): 13 observation, 3 single-action primitives (`interact-once`, `navigation-probe`, `recover-input`), 12 fixed C# composites (`idle-cycle`, `navigation-visit`, `travel-card`, `fairgrounds-visit`, ...), `mcp`. The class comment rules out a generic script runner. | Code | Yes |
| **Routine graphs** | `RoutineGraph` JSON (`RoutineGraph.cs:6-21`, Rust mirror `routine_graph.rs`): nodes, edges `scene -> actionId -> expected scenes`, timeouts, max actions, outcome binding. `RoutineRunner` is pure (proposes, needs a receipt and a newer matching frame). CLI: `--verify-routine`, `--replay-routine` (offline). | **Data** | **No**: live use only through C#-built graphs (`W101IdleCycle.Graph`, combat turn) with hard-coded trusted action sets |
| **Teaching** | `--teaching-record` (video, keys, telemetry) -> review/annotate -> `--teaching-export-card` = a one-edge RoutineGraph from free-text trigger/action/outcome. | Data out | Offline only |
| **Job deck / cards** | `JobCardSpec` (`JobDeck.cs:8-11`): routine id + settings + priority/copies/attempts/cooldown + `fact eq/gte/lte` conditions. Deck = priority list gated by fresh facts; one operation at a time. Routines registered in C# (`JobDeckRoutines.Create`); live adapters: quest, travel, dance, battle, fairgrounds, potions, inventory. No card-to-card links. | Card = data over a C# routine | Yes for the 7 adapters |
| **Goal cards** | 19 goals (`Maelstrom.W101GoalCards.json`) planned by Rust `maelstrom-goal-plan`; 22 referenced routine ids unresolved; plans never executed. | Data | No |
| **Game packs** | `pack.json` action tables bound by `W101PackActionBinder` to `IGameActionProvider.DispatchKeyAsync` (keys only). | **Data** | No (no CLI uses it; `WritesGame=false`) |
| **Rust planning** | `GoapPlanner`, mission `Conductor`, `PrimitiveCommand`, `IntentDecomposer`, CLI REPL in `maelstrom-platform`. | Code | Offline; the only C# bridge is read-only |

**The pattern:** the data formats already exist at two levels (routine graphs, pack action tables, card specs), but the three things that make
data executable live are hard-coded per feature: (a) which actions exist and how to send them, (b) which scenes exist and how to recognise them,
(c) which routines a card may run. Each new behaviour therefore needs new C#.

## 2. Target shape (no new hard-coding per behaviour)

```
Primitive catalog (JSON) ──► one generic executor ──┐
Scene registry   (JSON) ──► one generic recognizer ─┼─► RoutineRunner (exists, pure) ──► routine graphs (JSON, exist)
                                                     │                                        │
OperationScheduler + lease + control scope (exist) ──┘                     cards reference a graph (JSON) ──► deck (exists)
                                                                                                                   │
                                                              goal cards / Rust planner propose card sequences ────┘
```

- **Primitive catalog** (`games/w101/primitives.json`): each entry = id, kind (`key-pulse`, `key-hold`, `verified-click`, later `drag`),
  key or control id, duration bounds, allowed-from scenes, expected-after scenes, verification window. Seeded from the ~11 existing
  ModuleActions so nothing behaves differently.
- **Scene registry** (`games/w101/scenes.json`): scene name -> rule over observation fields (`tree.nativeIdle && !tree.menu`,
  `prompt == "Mini Game Sigil"`, OCR pane text, facts). Seeded from the scenes the current features compute.
- **Generic executor**: one CLI verb that runs one catalog primitive under the existing scheduler/lease/countdown, observes before and after,
  and reports whether the expected scene appeared. The C# stays trusted; the JSON only selects among validated, bounded primitives.
- **Generic routine runner**: one CLI verb that runs a routine graph JSON live, resolving action ids through the catalog and scenes through the
  registry. Gate: the same file must first pass `--verify-routine` and replay clean against a recorded session.
- **Cards**: one registered routine `routine.graph` whose setting names a graph file, so a new card is a new JSON file. Add optional
  `onSuccess`/`onFailure` next-card links and fact outputs for chaining.
- **Loops/goals**: goal cards and the Rust planner propose card sequences; the C# deck executes them under the one input owner. Rust remains a
  proposer (it never holds the lease).

Unchanged invariants: one input owner, countdown, takeover wins, cleanup verification, per-run owner go for anything that writes, no unattended
background mutation, red lines (no teleport/speed/fly, nothing server-suspicious).

## 3. Order of work

| Phase | Deliverable | Live proof (owner go per run) | Builds on |
| --- | --- | --- | --- |
| **0. Manual primitives (now)** | Use what exists: `module-observe`, `interact-once`, `navigation-probe`, `idle-cycle` modes. | Done today: idle mode (0 inputs) and round-trip (2 inputs), both verified. | - |
| **1. Primitive catalog + executor** | `primitives.json` seeded from existing ModuleActions; `--cli primitive --action <id>` with before/after observation; offline tests (validation, bounds, unknown ids refused). | Run each primitive once: ESC wake, Idle click, X at a prompt, Space in a dialogue, short W/A/D pulses. | Scheduler, ControlScope, ModuleInput, module observation |
| **2. Scene registry + recognizer** | `scenes.json` + one recognizer over module observation; facts as data; replay tests against saved observations. | Observation only: registry scenes agree with current features' scenes. | Phase 1 observation |
| **3. Live routine runner** | `--cli run-routine <graph.json>` (catalog + registry + existing `RoutineRunner`); first port: the idle round-trip as JSON, compared receipt-for-receipt with the C# version. | JSON idle round-trip; then a 3-4 step JSON route (walk to a prompt, X, dialogue Space, back to Idle). | Phases 1-2, existing graphs |
| **4. Cards over graphs + chaining** | `routine.graph` card type; `onSuccess`/`onFailure`; teaching export validated against catalog/registry; multi-step exports. | A deck of two JSON cards chained by success. | Phase 3, existing deck |
| **5. Loops and planning** | Goal cards bound to graph cards; Rust planner proposals shown for approval, then run by the deck. | A short supervised quest loop. | Phase 4, goal cards, Rust planner |

Parallel, not blocking: combat qualification on 12fe6958 (runbook `docs/PHASE3_12FE6958_QUALIFICATION_RUNBOOK.md`) and the remaining
hypotheses; combat later becomes a set of catalog primitives and scenes like everything else.

## 4. First concrete step

Phase 1, offline first: write `games/w101/primitives.json` for the existing ~11 primitives, a loader with strict validation (reusing
`ModuleAction`/`ValidateActions` bounds; a separate, explicitly bounded `key-hold` kind for movement up to the existing 300 ms navigation limit),
and the `primitive` CLI verb behind the existing module-action opt-in. It needs C# changes in `MaelstromCli.cs` (which has other agents'
uncommitted edits) and a rebuild in the coordinator's build slot, so it needs the owner to assign that slot or the coordinator to do the build.
