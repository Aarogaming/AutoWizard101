# Modern engineering practices applicable to Maelstrom (2026-11-26)

Thesis: Rust's real gift is not the language but an **operating standard** — make illegal states
unrepresentable, make absence explicit, make ownership single and visible, fail closed at
boundaries. Maelstrom already follows much of this in spirit; the next gains come from extending
that discipline across the *whole system*, not adding more isolated robust parts.

## 1. Rust-style operating standard (highest leverage)

| Practice | Maelstrom today | Next |
|---|---|---|
| Single owner / no aliasing | `GameInputLease`, `SharedLease`, doctrine P0 | typestate for "admitted vs unadmitted" operations so dispatch cannot be called without a lease |
| Explicit absence (`Option`/`Result`) | `None` facts, `Unknown` qualification, `OperationOutcome` | reject `null`/`default` at every boundary; no `??` fallbacks that invent state |
| Exhaustive enums, no silent default | `OperationState`, `FrameVerdict`, gate tiers | error on unknown enum values in JSON/versioned receipts; versioned enums with migration notes |
| RAII cleanup | `await using` scheduler, `W101ControlScope` | cleanup proof as a typed token, not a bool checked by convention |
| Capability tokens | `capability_token.rs`, MCP default-deny | one capability per backend adapter (read memory / dispatch / publish); no ambient authority |
| Const/generic bounds, zero-cost contracts | SHA pins, bounded JSON sizes, `warnaserror` | compile-time budgets where possible, runtime bounds elsewhere — both recorded in receipts |
| Freeze / immutability | `OperationRequestSnapshot.Freeze`, immutable catalogs | immutable `MovementProfile` / route versions; changes are new versions, never mutation |

## 2. Formal & verification engineering

- **Property-based testing** (QuickCheck/proptest style, stdlib-seeded here): generate random
  inputs and assert invariants for registry ingest, catalog map, route planner, gate scoring.
- **Model checking / TLA+-style specs** for scheduler + lease lifecycle (single owner, no restart,
  no retry after ambiguous outcome) — write properties in prose + executable assertions.
- **Differential testing** — we already compare C# ↔ Rust combat/damage/navigation; extend to
  every shared contract.
- **Mutation testing** — the Diego draft already mutates offsets to prove tests fail; do this for
  catalog/calibration/route constants.
- **Golden + replay tests** from saved captures; deterministic seeds everywhere.
- **Fault injection at seams** (denied lease, stale frame, rejected pin, timeout) — deterministic
  fakes, never a live client.

## 3. Robotics / control theory (partly covered in `ROBOTICS_PATH_SMOOTHING.md`)

- State estimation with **uncertainty** (Kalman/complementary filter over pose + zone facts)
  instead of a single point; `CurrentLocationService` should carry confidence.
- **Velocity obstacles / ORCA** for dynamic enemies; we currently use static `MobHazard` radii.
- **Behavior trees** already exist in Rust for combat — apply the same preemption to navigation
  and repeat loops (doctrine P4).
- **Feedback, not open loop**: every dispatched pulse must be followed by an independent
  observation; current `PathFollower` already requires this.

## 4. SRE / distributed-systems practice

- **Trace/correlation IDs** spanning observe → decision → dispatch → outcome across C#/Rust/Python.
  Receipts today are per-operation; a run trace would make the whole chain auditable.
- **Idempotency keys** for submissions (we have GUID job IDs and duplicate rejection) — extend to
  backend adapter ingests so replaying an episode does not double-count.
- **Circuit breakers** for repeated failed recovery: after N failed resumes, stop the routine and
  require explicit restart (doctrine P3 is close).
- **Error budgets / SLOs** per adapter (cleanup confirmation rate, false-verdict rate) — measured
  from saved runs, never from stub receipts.
- **Canary/feature flags** per mode (SAFE vs NORMAL already exist); promote a profile version to a
  small subset of runs first.
- **Graceful degradation**: unknown build → R0 read-only; candidate fact → no action authority.

## 5. Scientific practice

- **Reproducible experiments**: seed + pin + versioned profile + saved inputs in every report.
- **Ablation studies**: turn each influence off in replay to prove it contributes (experience loop).
- **Bayesian evidence updating** for candidate confidence rather than boolean "observed".
- **Statistical process control** for drift detection in reader values (control charts over
  saved observations) — flag a patch's changed distribution before live use.

## 6. What NOT to copy
Self-modifying code / unattended learning, network manipulation, continuous actuator models that
don't match key pulses, distributed consensus, anything that weakens single-owner input or
takeover.

## Application order (ROI)
0. Property-based invariant tests over existing pure seams (this pass).
1. Typestate/capability seam for write-capable operations.
2. Trace/correlation ID through receipts.
3. Confidence-carrying location + velocity-obstacle influences.
4. SLO dashboards over saved-run evidence; canary profile promotion.

## Phase 0 status — DONE (2026-11-26)

`tools/property_invariants.py` generates seeded random inputs and asserts invariants over the
backend registry (version monotonicity, no unknown/cross-build entries, idempotent replay), the
derived catalog map (alias targets canonical, unwired tools registered), and the zone planner
(determinism, typed legs, fail-closed on unknown zones). 100+50+100 generated cases per default
seed; 2/2 wrapper tests, deterministic across seeds.

## Phase 1 status — DONE (2026-11-26)

`WriteCapability&lt;TState&gt;` encodes write authority in the type: `Unadmitted` has no dispatch
surface, `Admitted` alone has `DispatchAsync` (as an extension, so the unadmitted type cannot
reach it even by reflection). `Admit` checks WritesGame / non-delegated input / lease
CanDispatch / same owner / no recovery latch / verified owner — all-or-nothing, fail closed.
8/8 tests; 107 capability/doctrine/adapter tests green. No live lease or input used.

## Phase 2 status — DONE (2026-11-26)

`TraceContext` now exists in all three layers with one format (`docs/TRACE_CORRELATION.md`):
C# `TraceContext`, Python `tools/trace_context.py`, Rust `maelstrom_core::trace_context`.
Root/child spans share a 32-hex trace id, link via 16-hex parent span id, and fail closed on
invalid input. IDs are opaque correlation values — no capability, identity or authority.
C# 3/3 + 35 filtered suite, Python 3/3, Rust 2/2, workspace check clean. No live calls.

## Phase 3 status — DONE (2026-11-26)

`CurrentLocation` now carries `Confidence` = the weakest of three qualified factors
(zone/pose/epoch); zero, non-finite or out-of-range factors fail closed to `unknown`.
`VelocityObstacleService` computes closest-approach urgency for moving hazards and emits
`DirectionInfluence`s whose weight reflects confidence and time-to-collision; the output is
still clamped by `DirectionFieldService` and never moves anything. 17 focused tests;
295 location/velocity/direction/navigation/doctrine tests green.

## Phase 4 status — DONE (2026-11-26)

`tools/run_slo.py` scores saved-run evidence against SLOs (cleanup confirmation, hook restoration,
no input on look/watch, goal verification, no recovery), with absent fields counting as failure
and a minimum sample count. `canary()` produces a promote/hold decision with a rollback target,
never a live change. 6/6 tests; CLI smoke on synthetic evidence produced a decision record.
All four engineering phases are now implemented offline.

## Experience loop closure — DONE (2026-11-26)

`tools/experience_loop.py` records versioned episodes (trace, build, profile, monotonic steps,
terminal receipt) and scores efficiency/smoothness/safety into `slo_evidence`; that evidence feeds
`run_slo.score` and `canary()` directly. 4/4 tests; smoke: 25 candidate episodes → SLO pass →
`promote-candidate` decision with rollback target. No behavior change, no live run, no self-modification.
