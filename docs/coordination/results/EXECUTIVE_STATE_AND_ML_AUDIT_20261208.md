# Executive-state and ML-unlock audit — 2026-12-08

Status: **read-only audit**. No build, live test, capture, input, install, dependency add or game action was performed. Tools used were `cargo xtask`, `git` and file reads. Claim: `CORE-EXECUTIVE-STATE-AUDIT-01`.

Scope: current HEAD after `c59a3d33` (Rings 0–4 host calibration, commissioning, Markov brain, glass, twin and refinery), the 2026-12-08 owner direction at `dac1749c` (Calibrate tier, host-only live work), `docs/SQVS.md`, `docs/coordination/PROPOSED_CHANGES.md`, `docs/coordination/LIVE_QUALIFICATION_RECORD.md`, and the Rust module graph.

## 1. Short answer

The system is **not short of capabilities**. It is short of one **executive operating-state loop** that binds them. The pure kernel and host already contain player-emulation cognition, calibration, governance, Markov fault prediction, digital twin and refinery modules; most of them are built offline and exposed as host commands. What is missing is a single authoritative loop that:

1. owns the current reality mode and session state,
2. fuses context into one bounded state snapshot,
3. routes candidate actions through typed requests,
4. lets deterministic gates and calibrated graders decide what becomes `Verified`,
5. dispatches through the one lease, and
6. records the outcome back into replay/evidence/refinery.

The ML unlock is **not “add Burn weights now.”** It is to feed the existing zero-heap, advisory ML surfaces with verified corpora and receipts, then compile proven results down into deterministic cards/rungs. External crates stay parked.

## 2. Current strengths

- **Kernel semantics:** `crates/maelstrom-core/src/ontology.rs` (7 primitives), `crates/maelstrom-core/src/universal_goal.rs` (12 frozen verbs, `BuildSpec`, `WorkspacePortfolioScheduler`), `crates/maelstrom-core/src/operation_envelope.rs`, `crates/maelstrom-core/src/card_stack.rs`, `crates/maelstrom-core/src/data_service.rs`.
- **Host/safety:** one `RustJobDeckHost`, byte-0 lease, hard-stop guard, `crates/maelstrom-core/src/dispatch_supervisor.rs`, `crates/maelstrom-core/src/durable_scheduler.rs`, `FocusMux`, `PermissionPolicy`/`FLOOR_DENIED_ACTIONS`.
- **Rings 0–4 built offline:** `crates/maelstrom-platform/src/calibration_runner.rs`, `crates/maelstrom-core/src/engine_profiler.rs`, `crates/maelstrom-platform/src/hud_discovery.rs`, `crates/maelstrom-platform/src/font_bootstrap.rs`, `crates/maelstrom-platform/src/autocalibrate.rs`, `crates/maelstrom-reflex/src/flow_kinematics.rs`, `crates/maelstrom-core/src/gamer_cognition.rs`, `crates/maelstrom-core/src/markov_troubleshooter.rs`, `crates/maelstrom-core/src/digital_twin.rs`, `crates/maelstrom-core/src/metabolic_refinery.rs`, `crates/maelstrom-core/src/epigenetic_traits.rs`, `crates/maelstrom-platform/src/steward_provider.rs`, `crates/maelstrom-platform/src/remote_gateway.rs`, `crates/maelstrom-platform/src/overlay_window.rs`.
- **SQVS matrix:** `docs/SQVS.md` binds Gates A–F to automated checks; `SQCF` generation is in `crates/maelstrom-platform/src/autocalibrate.rs` / `"sqcf-generate"`.
- **GlassBox:** `cargo xtask verify-glassbox` PASS: 8 crates, `unwrap_expect=0`, `undocumented_unsafe=0`.
- **Board/gate:** `cargo xtask verify-board` PASS; CLAUDE-style role handoff and deterministic gates are recorded in `PROP-MODEL-HANDOFF-GATES-01`.

## 3. Weaknesses right now

### 3.1 Wide offline surface, narrow live evidence
Most new modules are built and unit-tested, but live qualification remains concentrated in fixture receipts. D1 Observe, D3 safety, D4 W101 reads, D5 cartridge-to-action and D6 desktop lifecycle are still open in `RUST-BUILT-UNQUALIFIED-INVENTORY-01`. `SQVS` Gate A–F checkboxes are marked `[x]` for offline bindings; that is not live production qualification.

### 3.2 Executive state is fragmented
Current state lives in several places: `RustJobDeckHost` fields, `data_service` provider slots, `DispatchSupervisor`, `DurableOperationScheduler`, `NormalizedScreenState`, `GamerFocusScratchpad`, `ValenceState`, `MarkovTroubleshooter`, `DigitalTwinProfile` and `ReplayIndexStore`. There is no one snapshot that answers “what reality mode, target, epoch, goal, active card, context, risk and authority state are we in right now?”

### 3.3 Calibrate tier is new and not fully proven
`OnboardPermissionMode::Calibrate` is owner-approved and implemented, but 3-pass `Candidate→Verified` promotion and 5-fail `Stall` export need live receipts inside the host, not just mock-frame tests. Host-only execution is correct, but the examples retirement list still has entries to drain.

### 3.4 Cross-target continuity is still fragile
`MIXED-TARGET-CONTEXT` FAIL, installed cross-game knowledge-isolation FAIL and pack-identity FAIL show that target switches can leak old facts. Debug fixes passed; installed-release parity is pending. Every fact needs `target_id`, `workspace_id`, `epoch`, `observation_ms`, `source` and confidence.

### 3.5 Universal language is not yet a single contract
`CapabilityVerb`, `UiWidgetKind`, `AdapterManifest` sensors, `knowledge_db` and pack JSON each have partial vocabularies. The native lexicon exists in pieces; game-local aliases and provenance-bound mappings are not yet enforced by one validator. Without that, “porting by mapping labels” remains a design idea.

### 3.6 Character preservation is weaker than character action
`crates/maelstrom-core/src/digital_twin.rs`, `crates/maelstrom-core/src/epigenetic_traits.rs` and `crates/maelstrom-core/src/metabolic_refinery.rs` model persona and trait consolidation, but there is no durable character-preservation policy spanning save/session identity, inventory/currency/spending semantics, snack/restart policy and recovery. W101 exceptions permit bounded actions but do not themselves constitute a preservation contract.

### 3.7 ML is parked behind missing evidence pipelines
`ort` is present; `candle-core`, `burn`, mistral.rs, RF-DETR weights, SLM/VLM operators and JEPA remain parked under 4-vector conditions. The pure-Rust advisory surfaces (`crates/maelstrom-core/src/ternary_hdc.rs`, `crates/maelstrom-core/src/intelligence_ladder.rs`, `crates/maelstrom-core/src/markov_troubleshooter.rs`, `crates/maelstrom-core/src/gamer_cognition.rs`) exist but lack versioned corpora, tuners and holdout gates. `PROP-ORGANELLE-01` is `implementing` at the ladder level, not a trained system.

### 3.8 Proposal/spec drift
`docs/ROADMAP.md` R1–R3 and older sections still describe C#/Python dual-host retirement. `docs/coordination/PROPOSED_CHANGES.md` holds many entries whose modules landed but whose status is stale. The full-spec audit at `docs/coordination/results/FULL_SPEC_PROGRESS_AUDIT_20261205.md` records this; the register needs a reconciliation pass.

### 3.9 Working-tree and branch duplication
`docs/coordination/results/UNIFIED_HEAD_DUPLICATION_AUDIT_20261205.md` found 10 branches with unique commits, untracked modules with no owner, staged Studio work and no-git snapshots. Until HEAD is unified, “what is current?” remains ambiguous.

## 4. The executive operating-state system to build

Name it `ExecutiveState` / `HostExecutive`, owned by `maelstrom-core` (pure state machine) and driven by `RustJobDeckHost` (only live owner). It should hold one bounded snapshot per tick:

```text
ExecutiveFrame {
  epoch, host_clock_ms, target_identity, workspace_id,
  reality_mode: EmbodiedAvatar | DiegeticInterface | DesktopMetaSpace,
  permission: Observe | Calibrate | Play,
  resume_policy: SAFE | NORMAL,
  goal_stack: [UniversalGoal],
  active_card, active_capability,
  context: observation facts + normalized screen state + egocentric frame,
  risk: valence tier + TTF/TTR + Markov H(S) veto,
  authority: lease held? pin verified? cleanup verified? takeover latch?,
  evidence: last receipt IDs + replay index keys,
  degradation: Detent 0..2 + sensor health + unknown reasons
}
```

### Tick loop

1. **Refresh observation** — fresh frame/audio/sensor snapshot with monotonic `tick_id`; reject stale or cross-epoch facts.
2. **Normalize** — map game-local labels to the native lexicon; produce `NormalizedScreenState` + `EgocentricFrame` + typed predicates.
3. **Cognize** — `GamerFocusScratchpad` compresses to 7 chunks; `TTF/TTR` sets survival tier; `MarkovTroubleshooter` gives 3–5 step risk; `DigitalTwinProfile` supplies humanized timing envelope.
4. **Plan** — `UniversalGoal`/`BuildSpec` produces candidate capability steps with preconditions/postconditions; `WorkspacePortfolioScheduler` arbitrates across wizards/workspaces.
5. **Gate** — `PermissionPolicy`, `keep_out_semantics`, `ReversibilityTier`, lease ownership, calibration status, hard-stop and takeover all must pass. ML never bypasses this.
6. **Actuate** — one lease, `TypedFunctionRequest`, `OperationEnvelopeV1`, `leaf_executor` or `run-card`; sweep parameters only under `Calibrate`.
7. **Verify** — fresh after-frame, engine grader, postcondition, cleanup proof; on failure emit `Stall` bundle instead of retry spam.
8. **Record** — `EvidenceChain`, `AuditChain`, `ReplayIndexStore`, `SQCF` fields, refinery yield.

This turns the current collection of modules into an operating state machine with executive actuation while preserving `Facts ≠ Authority ≠ Actions`.

## 5. Player emulation, desktop use and character preservation

- **Player emulation:** `RealityMode::EmbodiedAvatar` uses egocentric polar percepts, efference-copy discrepancy, `SomaticTwinParams`, `InputBufferPhaser`, WASD sigma-delta and relative look. Every action is graded on a fresh frame.
- **Diegetic interface:** menus/dialogue use `UiWidgetKind`, `MenuGraphSpec`, font atlas and hover-first affordance discovery; destructive/purchase/volume labels stay `keep_out`.
- **Desktop use:** `DesktopMetaSpace` uses `DesktopMetaSpace` UI graph, `FocusMux`, non-activating glass and `RealityMode` transitions under one scheduler.
- **Character preservation:** add a `PreservationPolicy` to `ExecutiveFrame`: per-character identity, inventory/currency snapshot, spend/snack/restart permissions, save/recovery anchor and “no irreversible mutation without explicit policy” floor. `ExactIdentityRef` binds identity; `SoftProfile` is advisory. This is the missing bridge from “can act” to “acts like a caretaker of the character.”

## 6. How to unlock the ML parts

Use the ladder in the correct order:

1. **Deterministic floors first:** `ontology`, verbs, envelopes, GlassBox, replay scorecard, SQVS. These are the ground truth.
2. **Classic/quasi ML now:** `crates/maelstrom-core/src/classic_ml.rs` (bandits, CMA-ES, Hoeffding trees), `crates/maelstrom-core/src/ternary_hdc.rs` (cold-start priors), `crates/maelstrom-core/src/markov_troubleshooter.rs` (online O(1) fault model), `crates/maelstrom-core/src/gamer_cognition.rs` (7-slot funnel, TTF/TTR). Feed them only verified receipts from `ReplayIndexStore`; publish `Candidate` facts only.
3. **Compile proven policies down:** `intelligence_ladder.rs::CompiledIntelligencePromotion`, `markov_troubleshooter` crystallization into `LadderRung`s, `crates/maelstrom-core/src/metabolic_refinery.rs` quotienting into `/cortex/universal/`. A policy that survives held-out replay becomes a deterministic card, not a runtime authority.
4. **ONNX inference next:** `ort` (`load-dynamic`) with PP-OCRv5/RF-DETR weights under SHA-256 + SPDX sidecar checks, control ring only, `LocalOnly`, never in `maelstrom-core`. Use `FoveatedSensorSupervisor` so inference runs only on changed ROIs.
5. **LLM/SLM/VLM last:** mistral.rs or a local operator SLM behind `LocalOnly`, `AiUtilityRole`, `adjudicate_ai_utility_output`, `PrefixCacheGuard`, `DiagnosticCycleBreaker`, GBNF outputs and zero actuation authority. `PROP-STUDIO-STEWARD-01` already defines the host/remote contract.
6. **Training corpora:** versioned captures, labels, source hashes, calibration/held-out splits, replay grade and promotion receipt. Without this, weights are toys.

Never let a model grade its own homework: deterministic gates and independent tests sit in the middle (`PROP-MODEL-HANDOFF-GATES-01`).

## 7. Bounded next order

1. **Unify HEAD** (`docs/coordination/results/UNIFIED_HEAD_DUPLICATION_AUDIT_20261205.md`): declare `maelstrom/rust-architecture-v1` canonical, triage 10 unique branches, assign 23 untracked paths, prune only temp worktrees.
2. **Define `ExecutiveFrame` and one tick loop** in `maelstrom-core` with pipe/MCP `executive-frame`/`executive-step` Observe-only endpoints.
3. **Wire existing rings into that loop**, not into new standalone binaries: `run-card`, `markov-troubleshoot-eval`, `autocalibrate-step`, `sqcf-generate`, `digital_twin`, `metabolic_refinery`.
4. **Target-scoped context fence:** epoch, fact source, cross-target rejection; qualify with A→B→A holdout.
5. **Character PreservationPolicy** plus identity/save/inventory/spend gates.
6. **ML corpus gate:** replay-derived training sets, classic/ternary/Markov first, ONNX and SLM only after 4-vector + holdout evidence.
7. **Retire stale spec entries and fix R1–R3 docs** to reflect C# removal.

## What this evidence does not prove

This is a static audit of current source and committed specifications. It does not prove live correctness, that the executive loop will be easy to implement, that ML will improve play, or that character preservation can be enforced across every game. No build, test, live session, capture, input, install or game action was run for this report.
