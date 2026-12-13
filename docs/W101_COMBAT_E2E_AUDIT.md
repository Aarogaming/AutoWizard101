# W101 combat E2E audit — M0 (2026-11-25, root)

Rolling (W101-DUELING-DIEGO). Question: where does the auto-combat E2E run, and what is
wired to what? See the longer report in the session reply.

## Live paths that exist

- **C# native (bounded, live-candidate):**
  - `Program.cs` (CLI) → `W101LiveBattleVisit.RunAsync` (verified window, replayable receipts)
    → `W101CombatBattleOperation.Prepare` (v4) → `W101CombatTurnOperation` (v3) per turn:
    snapshot → plan → dispatch with gates.
  - `w101.battle` routine (JobDeckRoutines): `battle:` is wired via `JobDeckHost.PrepareBattle`;
    when unset the card says "Preparation only · live combat runtime not connected".
- **Rust engine (actuating):** `AutonomousGameEngine` + `CombatSessionOrchestrator.step`
  (evaluator → `CombatActuator` streamers) and the FFI surface `MaelstromRustBridge`
  (`maelstrom_create_offline`, `maelstrom_execute_cli`, `maelstrom_tick_and_is_clean`).

## Findings

1. **Rust FFI is wired but unused** — `MaelstromRustBridge` (DllImports, `ExecuteCli`,
   `TickAndIsClean`) has 0 users in `ProjectMaelstrom`. Verify the native host before
   removing or connecting it.
2. **Stale docs** — COMBAT_TURN_EVALUATOR.md (audit 2026-11-19) says nothing calls the
   Rust evaluator; true today (`autonomous_game_engine`, `maelstrom-ffi`,
   `combat_session_orchestrator` all call it). Rewrite or revert the doc.
3. **Two decision engines** — Rust `CombatTurnEvaluator` (heuristic) vs C#
   `ModernCombatCalculator`/`CombatMctsSimulator` (MCTS). Reconciliation: M1
   (`docs/W101_COMBAT_EVAL_COMPARE.md`, `W101CombatEngineComparisonTests`, Rust parity tests;
   scenario S1/S2/S3).
4. **BT proposals go nowhere** — `behavior_tree_w101.rs` sets `proposal_channel`; no C#
   consumer exists and it is never cleared.
5. **Python E2E is offline-only** — readers are bounds-checked; no pipeline joins them to
   live predictions.
6. **MCTS path has no e2e test found** (`ActiveCombatCard`, `w101.battle`).

## Open for next owners

- M2: C# e2e on the bounded path (owner scope). M3: retire the Rust path if C# wins M1.
- R2/R3 risk items (hooks, client-local writes) — separate design pass.

Claims: `COMBAT-E2E-AUDIT-M0`, `COMBAT-ENGINE-RECON-M1`.
