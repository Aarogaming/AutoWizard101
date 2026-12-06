# Combat engine comparison & reconciliation — W101 (M1)

2026-11-25. Rolling. Question: which decision engine is canonical — the Rust
`CombatTurnEvaluator` (crate `maelstrom-w101`) or the C# side (`ModernCombatCalculator` +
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
- Rust side: scenario parity tests in `crates/maelstrom-w101/tests/combat_turn_evaluator_tests.rs`
  (asserts `evaluate_turn` decisions on S1–S3).

## M3 — engine settle (2026-11-25): both engines run on S1–S3

Dumps emitted by `m3_dump_scenarios_for_comparison` (Rust) and `M3_DumpScenariosForComparison` (C#):

| Scenario | Rust `CombatTurnEvaluator` | C# `ModernCombatCalculator` | Verdict |
| --- | --- | --- | --- |
| S1 Firecat, no blade | `PlayCard Firecat dmg=60.0 lethal=false` | `total=60.0 lethal=False castable=True` | **agree** |
| S2 Firecat + blade | `PlayCard Firecat dmg=180.0 lethal=true` | `total=61.0 lethal=False` | **disagree (100×)** |
| S3 cost 10 vs 5 pips | `Pass reason=No affordable cards for available pips` | `castable=False` | **agree** |

### Root cause of the S2 divergence — unit convention, not a formula bug

- Rust `damage_estimate`: `multiplier *= 1.0 + blade` → blades are **fractional** (`0.35` = +35%).
- C# `CalculateDetailedDamage`: `mult = 1.0 + (blade.Percent / 100.0)` → blades are **percent**
  (`35.0` = +35%).

Both are structurally the same `1 + x` multiplier, but a value copied across the boundary without
conversion is a **100× error**. Pinned by tests on both sides:

- Rust `m3_pinning_blade_unit_is_fractional`: no blade → `60.0`, `0.35` → `81.0`.
- C# `M3_PinningBladeUnitIsPercent`: no blade → `60.0`, `Percent 35.0` → `81.0`.

### Verdict

- **Canonical decision engine for the live path: C#** (`ModernCombatCalculator` +
  `CombatMctsSimulator`). Reason: it sits on the admitted scheduler/input-lease path that
  produces receipts (`Program.cs` → `W101LiveBattleVisit` → `W101CombatBattleOperation`);
  the Rust evaluator's live consumer (`MaelstromRustBridge`) has 0 users (M0).
- **Rust stays** as the offline second opinion / `CombatSessionOrchestrator` actuation path,
  **not** retired: it is the only engine with an actuation state machine and receipts today.
- **Mandatory boundary rule:** any value crossing Rust↔C# (FFI, JSON, blackboard) converts
  blades/traps/gear explicitly: `rust = csharp_percent / 100.0`.

### M3 follow-up — gear / traps / resist / critical (2026-11-25)

Dumps (`m3_dump_defense_scenarios_for_comparison` on both sides) with a 100-damage Firecat:

| Scenario | Rust | C# | Verdict |
| --- | --- | --- | --- |
| baseline | 100.0 | 100.0 | agree |
| gear +25% | `0.25` → 125.0 | `25.0` → 125.0 | numeric agree, **unit differs** (fraction vs percent) |
| trap +25% | `0.25` → 125.0 | `25.0` → 125.0 | numeric agree, **unit differs** |
| resist 20% | `0.2` → 80.0 | `20.0` → 80.0 | numeric agree, **unit differs**; Rust's StatRebalance curve only bends above 0.5 |
| critical | chance `0.5` × bonus `0.5` → 125.0 | `isCritical=true` → 125.0 | numeric coincidence, **semantics differ**: expected value vs deterministic roll |

Boundary rule (generalizes the S2 blade finding): **every** percent-valued field crossing
Rust↔C# converts as `rust = csharp_percent / 100.0`. Critical must never be treated as equivalent
— an expected value is not a rolled hit.

C#-only mechanics: gear soft cap above 150%, pierce/shields, flat damage/resist, weaknesses.
Rust-only: depleting wards, boss damage-cap cheats, resist curve above 0.5, shadow transformations.
Neither set has been cross-validated; do not assume parity outside the table above.

### M3 DoT comparison (2026-11-25)

| Scenario | Rust | C# | Verdict |
| --- | --- | --- | --- |
| Boss requires DoT, hand has Big Hit 500 + Fire Dragon 100 | selects `Fire Dragon`, `estimated_damage=100.0` | `InitialHit=0`, `TotalDotDamage=100`, `FinalTotalDamage=100` | totals agree |

Structural difference: Rust folds the whole DoT into `base_damage` and reports one number; it
cannot separate initial hit from over-time damage. C# reports initial hit and DoT sum separately.
Correction (2026-11-25): `DoTDamage` is the **total** over-time amount, not a per-tick value —
`ModernCombatCalculatorTests.CalculateDetailedDamage_DoTTicksCalculatedAccurately` pins
Fire Dragon `BaseDamage=440, DoTDamage=351, DoTRounds=3` to hit 528 + dot 421 = 949 total.
`DoTRounds` is descriptive metadata (also used as a filter in `W101CombatPlanning.cs:105`), not a
multiplier. So there is no un-applied-rounds bug; the field name is simply ambiguous. Neither
engine's DoT timing is validated against the installed client.

### Still not compared

The C#-only/Rust-only mechanics listed above have no counterpart to compare against; they stay
documented, not assumed equivalent.

## Claims

- `COMBAT-ENGINE-RECON-M1` (root): doc + C# comparison tests.
- `COMBAT-ENGINE-SETTLE-M3` (root): M3 dumps + unit-contract pins + verdict.
- `COMBAT-E2E-AUDIT-M0` (root, done 2026-11-25): wire audit report.
