# Combat engine comparison & reconciliation — W101 (M1)

2026-11-25. Rolling. Question: which decision engine is canonical — the Rust
`CombatTurnEvaluator` (maelstrom-w51) or the C# side (`ModernCombatCalculator` +
`CombatMctsSimulator`)? M0 (wire audit) complete: both are wired, C# has a live path
(`Program.cs` → `W101LiveBattleVisit.RunAsync` → `W101CombatBattleOperation.Prepare`),
Rust has actuation (`CombatSessionOrchestrator.step`) + FFI (`MaelstromRustBridge`, 0 users).

## Decision (M1)

Both engines stay. They are different-but-complementary:
- **Rust `CombatTurnEvaluator`** — deterministic heuristic turn evaluator, standalone,
  unit-tested (11 tests), used by `AutonomousGameEngine` + `CombatSessionOrchestrator`.
- **C# `ModernCombatCalculator`/`CombatMctsSimulator`** — pure calculator + MCTS rollout
  (fast, in-tree, used by `ActiveCombatCard`/`w101.battle`).

Definitive canonical selection needs scenario comparison (below). If Rust wins, C# MCTS is
retired after a bounded e2e (M2). If C# MCTS wins, Rust is retained as a second opinion or
removed after the same e2e.

## Comparison protocol (M1)

Three shared scenarios, run through both engines (shared scenario constants documented in
each test file):

| ID | Setup | Question both answer |
| --- | --- | --- |
| S1 | Player Fire (5 normal + 1 power pip), hand: Fire Cat (DamageSingle, cost 4, base 60), enemy Life Hubert 120 HP | Castable? Is the cast lethal/targeted correctly? |
| S2 | Same + 2 active blades (Blade, School damage 2%) | Expected damage > S1 (blade multiplier applied in both)? |
| S3 | Hand card PipCost 10 vs 5 effective pips | Not castable in both? |

- C# side: `ProjectMaelstrom/ProjectMaelstrom.Tests/W101CombatEngineComparisonTests.cs`
  (asserts ModernCombatCalculator decisions on S1–S3).
- Rust side: scenario parity tests in `crates/maelstrom-w51/src/combat_turn_evaluator.rs`
  (asserts `evaluate_turn` decisions on S1–S3).

## Claims

- `COMBAT-ENGINE-RECON-M1` (root): doc + C# comparison tests.
- `COMBAT-E2E-AUDIT-M0` (root, done 2026-11-25): wire audit report.
