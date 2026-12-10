# Proposed Maelstrom changes — running register

This is a living document, not a plan, a claim, an approval or a build order. Snapshot: shared checkout `F:/Modlists/AutoWizard101`, HEAD `63c7056d`, 2026-12-01. Maintained under `CORE-PROPOSAL-REGISTER-01`. Post-review append at HEAD `1eb2e347` under `CORE-PROPOSAL-REGISTER-02`; learning/state append at HEAD `7e092e6d` under `CORE-PROPOSAL-REGISTER-03`. All snapshots are preserved because other lanes expanded the register between them. Rust-canonical audit update at HEAD `f553fb94` under `CORE-RUST-FIRST-DOCS-01`: Rust is the canonical runtime target; C# WinForms, the C# named-pipe host, C# installer and Python workers are transitional shipped surfaces, not the target architecture. Onboard/attach proposal append at HEAD `49035998` under `CORE-ONBOARD-PROPOSAL-01`. Baseline status sync & crate-candidates refresh at HEAD `d4a21570` (31/31 native `rmcp` tools landed in `7a001f71`, live named-pipe Studio E2E in `6c1898a7`). GlassBox mechanical enforcement, `CandidatePatchSet`/`AuditChain`, and 84-ID ROI/inboarding de-duplication audit at HEAD `63c7056d`.

This register is an agent-owned technical decision ledger. Entries may be added under a bounded claim without owner pre-approval. Technical choices are agent-decided and recorded with rationale, evidence, and duplication checks; owner-visible approval is reserved for mission changes, live authorization, and irreversible external actions. No proposal here grants permission to install, execute live gameplay actuation, touch a game process outside authorized scope, or promote a learned output to authority without passing evidence gates.

## How to maintain this file

1. **Repository audit** — for every change, name the exact committed file it extends or state that no such file exists. Re-run the audit when HEAD moves substantially.
2. **Self-audit** — check the duplication column against every other `PROP-*` entry. If two proposals overlap, mark `MERGE CANDIDATE`, name the surviving ID and park the other.
3. **Lifecycle** — `idea` → `audited` → `proposed` → `approved` → `implementing` → `admitted` → `released`, or `parked` / `rejected`. Only the coordinator advances state.
4. **Stable IDs** — never renumber. Superseded entries stay with a `superseded_by` note.
5. **Evidence gate** — every entry states what observation proves it works. A synthetic or offline pass is not a live qualification.

## A. Built baseline — committed and gated as of the snapshot

| Area | What exists | Evidence / paths |
| --- | --- | --- |
| Adapter skeleton | Declarative pin-to-skeleton manifest and starter decks | `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs`, `games/minecraft/decks.json`, `tools/adapter_manifest.py`, `tools/tests/test_adapter_manifest.py` (commit `0b20d75d`, `Local-Gate:` stamped) |
| Adapter commands | Pin/promote/test-sensor commands exposed on host and MCP; skeleton workbench UI | commits `144c0234`, `0b4008b6` |
| Manifest providers | C# `GameAdapterManifest`, Rust `adapter_manifest.rs` / `mimicry.rs`, Python validator, `OnboardingRegistry.ImportAdapterManifest` | paths under `ProjectMaelstrom/`, `crates/maelstrom-core/src/`, `tools/` |
| Actuation contract | `SchedulerActuationSeam.SubmitProposalAsync` in `JobDeckHost.Actuate`; fake `(k, up) => false` transport removed; fails closed when no runtime bound | `ProjectMaelstrom/ProjectMaelstrom/Utilities/JobDeckHost.cs` |
| Input ownership | C# `GameInputLease`, `OperationScheduler`, single owner, cancellation, hard stop, cleanup verification | `ProjectMaelstrom/ProjectMaelstrom/Utilities/` |
| Navigation | Canonical `MaelstromNavigation`: `PurePursuit`, `PurePursuitController` with lookahead, ~4.5° heading deadband, ~48.7° turn-in-place threshold, corridor speed clamp | `MaelstromNavigation/src/steering.rs`, `MaelstromNavigation/rust/core_steering.rs` |
| Global graph | `zone.nav` / `zonemap.nav` parsing, Dijkstra, costmap edges, cross-zone topology | `NavigationMap.cs`, `MaelstromNavigation/bridge/python/w101_nav_graph.py`, `crates/maelstrom-core/src/costmap.rs`, `crates/maelstrom-w101/src/world_topology_pack.rs` |
| Perception | ROI/template anchors, HUD scale resolution, WASAPI process audio, Goertzel splash detection, frozen-frame watchdog | `ContextAnchorRegistry.cs`, `CaptureFramePublisher.cs`, `ProcessAudioCapture.cs`, `crates/maelstrom-core/src/audio_cue.rs` |
| Replay evidence | Routine replay, receipts, decision traces, replay scorecard tool | `tools/replay_scorecard.py` (cherry-picked in `e047a4e1`), `tools/tests/test_replay_scorecard.py` |
| Governance | Board valid, response format and encoding checks clean, workstream snapshot fresh | `docs/coordination/claims.json`, `docs/coordination/workstreams.json` |
| Wave 1 (`W1-1..W1-6`) | 5-block manifest parity, `signal_cv`/`state_hash`/chroma-invariant sensors, MJT/AIMD/scan-code hygiene, core PLC lift + PackML `Holding` + `WindowedWatchdog` + `ACH`, scorecard `--ablate`/SPC/AAR, FFI ABI parity gate | commits `4c0205f1`, `0ad07d48`, `9c1fff46`, `9b40a024`, `f7346c7e`, `6d7e85c3` |
| Wave 2 (`W2-1..W2-4`) | `FilteredPid`/`DriveSupervisor`/`SyntheticImuVio`/APF costing, `ShadowObserver` bookmarks + `UiTransactionMachine`, `RecoveryBandit` + `Sequitur` skill miner, 4-zone `studio_shell` | commits `5fc64066`, `e5ca68e6`, `d2a653ca`, `0d7a2ab4` |
| Wave 3 (`W3-1..W3-4`) | `CausalDag`, `BeliefState` + `PhysicsFrames`, `DurableScheduler` + `SessionAnchor`/`ResourceGovernor`, `OnboardingWizardState` renderer, `ReproBundle` + LRU pruner + LAN policy | commits `88130cfe`, `a492ffa8`, `bdf26f62`, `22c84998` |
| Wave 4 Core (`W4-1..W4-2`) | 3-layer SFW gate + `LocalOnly` egress + `ReadOnlyBusSink`, 5-tier `intelligence_ladder`, opt-in `telemetry_oracle` policy (external crates/weights still gated on approval) | commits `031407da`, `b0e39f26` |
| Group A & Wiring | `rtrb`/`arc-swap` `kinetic_bus`, `rkyv` `binary_bus`, `rusqlite` WAL `ReplayIndexStore`, `wasmtime` `WasmAdapterHost`, `rmcp` `MaelstromMcpServer` (wired to workspace registry, replay index, ACH, WASM probe), `StudioWorkbench` pane, `GameAdapterRegistry` metadata | commits `1d4143a6`, `cab231b2`, `592d7fe2`, `fd3d1ff2`, `68d77a56`, `0d8ba5b4` |
| Control, Vision & Packaging | `discrete_pid` `0.3.0` (`discrete_control.rs`; removed 2026-12-02, no caller), `optical-flow-lk` `0.6.0` (`optical_flow.rs`), opt-in `--live-input` on `--deck-host`, `replay_scorecard` CI gate, `build_knowledge_db.py` in `build_desktop.ps1` | commits `0d8ba5b4`, `f4ede388` |
| Pure-Rust Live Host & Adapter Readiness | OS byte-0 `input_lease`, `SendInputScanCodeBackend` (+ relative mouse `PROP-LOOK-01` + `CursorLockGuard` + steering wiring), `wgc_capture`, `wasapi_loopback` (`WasapiLoopbackPump`, `ProcessAudioRing`, Goertzel cue), `winrt_ocr`, `DurableOperationScheduler`, `LlHookThreadGuard`, `HardStopHotkeyGuard`, `leaf_executor.rs` (postcondition + sequence runner + `--leaf-dry-run`), `RustJobDeckHost` named pipe (65 commands incl. `leaf-execute-sequence`, `w101-decode-*`, `w101-pet-dance-exit-eval`, `w101-scoped-hook-dryrun`, `w101-fishing-step`, `w101-gardening-status`), **31/31** native `rmcp` `MaelstromMcpServer` tool parity, `Win32TrayIcon` + `TrayHostController`, Rust Studio pack/pipe/install/W101 UI + live named-pipe E2E test, per-user installer (`rust_installer.rs`) + `scripts/build_desktop_rust.ps1`, `adapter_manifest.rs`, `TargetIdentityRule`, `adapter_sensors.rs` (+ `parse_hud_calib_rois`), GlassBox `SAFETY` audit, `pure_rust_host_e2e.rs` | commits `519ee0a3`..`7a001f71`; see `docs/RUST_FIRST_AUTOFILL_DIRECTION.md` and `docs/RUST_MIGRATION_PROGRESS.md` |
| GlassBox Gate, Kernel Primitives & Audit Chain | `[package.metadata.maelstrom] profile` (`kernel < control < presentation`), Tier-0 `tools/check_glassbox.py --strict` (`dep_direction_violations`, `native-policy.toml` 6-crate native C/`links` boundary, `/// hot_path` no-alloc/no-lock/no-unwrap, `tools/glassbox_baseline.json` ratchets), `TickRubricFrame` (`rubric_frame.rs`), `EvidenceChain` + SQLite `evidence_links` (`decision_record.rs`, `replay_index.rs`), `ContextBudget` (`data_hub.rs`), `McpToolPrivilege` + `PermissionPolicy`/`FLOOR_DENIED_ACTIONS` (`permission_floor.rs`, `mcp_host.rs`), `ScanMachine<R>` (`scan_machine.rs`), `DeltaVisionGater` (`delta_vision.rs`), 4 AutoWizard negative-contract guards (`negative_contracts.rs`, `negative_contract_invariants.rs`), digest-bound `CandidatePatchSet` (`virtual_patch.rs`), OS-locked SHA-256 hash-chained `AuditChainRecord` + `.tip` (`audit_chain.rs`) | commits `f4116755`, `3af3e274`, `484c5990`, plus `virtual_patch.rs` & `audit_chain.rs` |
| Transitional shipped surfaces | C# WinForms entry (`MaelstromHomeForm`), C# `JobDeckHost` 50-command pipe owner, `MaelstromSetup.exe`, C#/Python adapters and supervised workers, C-ABI live handle still using GDI `WinScreenCapturer` while the Rust host uses WGC | `ProjectMaelstrom/ProjectMaelstrom/Program.cs`, `JobDeckHost.cs`, `Installer/`, `MaelstromRustBridge.cs`; cutover still in progress |

## B. Built but re-verify before calling admitted

These were observed in earlier snapshots; their state may have moved with recent coordinator commits.

- `GameAdapterRegistry` and host adapter commands appear committed around `144c0234` and extended in `68d77a56`; confirm claim/release note before treating as admitted.
- `ProgramHarnessRouter` (`--deck-host`) now accepts opt-in `--live-input` via `ResolveDeckHostLiveRuntime` (`0d8ba5b4`, fail-closed without active `GameInputLease`); `MaelstromCli.cs` and `MaelstromTrayHost.cs` remain `Observe`-only (`liveInputRuntime: null`).
- Four pre-PROP-GOV-01 historical commits lacked `Local-Gate:` stamps (`b75d020a`, `32ca640f`, `ba2324a6`, `e8f18cd3`) and are frozen by exact 40-char SHA in `tools/local_gate.py` (`--strict-historical` lists them).
- `.github/workflows/ci.yml` runs blocking `local_gate.py --audit` (`3a505c6f`) and `replay_scorecard.py` baseline gate (`0d8ba5b4`).
- C# (`GameAdapterManifest`) and Rust (`VersionedBindingRegistry`) rollback models share matching unit-test cases (`CrossEnvironmentAdapterTests.cs` vs `mimicry.rs`); Rust is canonical going forward.
- The shipped interactive host is still C# WinForms; the Rust `RustJobDeckHost` is a parallel port. Do not treat Rust command parity as a completed cutover.
- Studio `GameSwitcher` and `ArbiterTelemetry` panes now sync with live `RustJobDeckHost` over named pipes (`83e15dd2`); live W101/Pet Dance/Fairgrounds loops and `w101_ui_tree` remain deferred per `docs/RUST_MIGRATION_PROGRESS.md`.

## C. Proposal register

### C0 — Post-Brainstorm Triage: Merge Consolidation & 4-Wave Execution Plan

Brainstorm harvest totaled **67 stable `PROP-*` IDs**. Per Rule 2 & Rule 4 above, overlapping entries are consolidated below under **10 surviving epic IDs** (merged children stay in Sections C1–C3 with `superseded_by:` notes so no history is lost), sequenced into **4 buildable Waves**:

#### Merge Consolidation Map (23 merged → 10 surviving epics)

| Surviving Epic ID | Merged Children (`superseded_by`) | Consolidated Scope |
| --- | --- | --- |
| **`PROP-ADAPTER-01`** | `PROP-CONTROL-PATTERN-01`, `PROP-PORTAL-WS-01`, `PROP-ABI-GATE-01` | 5-block canonical `manifest.json` (`Unbound` slots, Universal Verbs, Control Patterns, portal inheritance), dual-axis versioning, cross-language parity & FFI ABI gate. |
| **`PROP-ACTUATION-01`** | `PROP-EMULATION-01`, `PROP-INPUT-HYGIENE-01` | Bound production `DesktopInputRuntime`, MJT cursor motion, AIMD backpressure, cursor-lock guard, Dual-Dispatch scan codes (`KEYEVENTF_SCANCODE`), pre-lease modifier/IME hygiene & keybind import. |
| **`PROP-SENSOR-DEFAULT-01`** | `PROP-SENSOR-INVARIANT-01`, `PROP-UIA-DESKTOP-01`, `PROP-STATEHASH-01` | Default OCR + template + hybrid UIA readers, Lab/HSV chroma invariance, foveated Attention Saccades, and <1 ms edge-grid pHash off-graph freeze. |
| **`PROP-HYSTERESIS-01`** | `PROP-CV-PATCH-01` | `[0.0, 1.0]` deadband hysteresis, allostasis ($\Delta/\Delta t$), Eurorack `CV`/`Gate` DSP primitives, and optional offline Tsetlin Boolean clause distillation. |
| **`PROP-PLC-01`** | `PROP-PACKML-01`, `PROP-INTENT-01`, `PROP-SAFETY-REV-01` | 3-Phase Scan Cycle (`Input Image → Logic → Output Image`), 7-state PackML (`Suspending` vs `Holding`), durable `GoalIntent` + MTG-style LIFO stack, SFC qualifiers, `ReversibilityTier`, and `SaveSnapshotGuard`. |
| **`PROP-WATCHDOG-01`** | `PROP-ACH-01`, `PROP-ACTIVE-INF-01`, `PROP-SIMPLEX-01` | Windowed Watchdogs (`min_ms` + `max_ms`), 3-strike Circuit Breakers, <1 ms ACH failure matrix, bounded VoI epistemic probe, and NASA Simplex safety envelope. |
| **`PROP-DRIVE-01`** | `PROP-VIO-SYNTH-01` | Supervisory drive modes (`Go`/`Slow`/`Recover`/`Escape`), `FlowROI` stagnation, Synthetic-IMU VIO, corridor flow balancing/divergence, and EKF source switching. |
| **`PROP-COSTING-01`** | `PROP-SPATIAL-01` | Dynamic stigmergic edge impedance, APF gradient shaping, and pluggable spatial providers under `NavigationConductor`. |
| **`PROP-ORGANELLE-01`** | `PROP-NEURAL-PERCEPT-01`, `PROP-NEURAL-POLICY-01`, `PROP-NEURAL-VLM-01`, `PROP-JEPA-01` | 5-Tier "Compiled Intelligence" ladder (`OxiZ` SMT → MCTS → Bandits/`CMA-ES` → `Burn` Policy-Value + Apache-2.0 `RF-DETR` + JEPA → Local Operator SLM). |
| **`PROP-DISTILL-01`** | `PROP-KNOWLEDGE-INGEST-01`, `PROP-FOUNDRY-01` | 3-level continual distillation (human demos + Shadow Mode + offline wiki ingest + Adapter Foundry `.wasm` synthesis + long-horizon Bevy playtest capstone). |

#### 4-Wave Execution Roadmap

**Core Separation Invariant ("Thin Adapters, Capable Core"):** Game adapters stay strictly game-specific (data, bindings, game-only mechanics); all generic capabilities (PLC ladder logic, PackML dispatch, safety vetoes, kinematics, OCR/Lab-HSV/pHash sensors, ACH diagnosis, windowed watchdogs, replay scoring) live in `maelstrom-core`, `maelstrom-platform`, and shared C#/Python tooling. See [WAVE1_BUILD_PLAN.md](WAVE1_BUILD_PLAN.md) for the complete audited handoff brief.

- **Wave 1 — Lock the Floor *(Zero New Production Crates; Audited Against HEAD)*:**
  - `W1-1` (`PROP-ADAPTER-01` + `PROP-SAFETY-REV-01`): Backward-compatible `#[serde(default)]` 5-block fields on `AdapterManifest` (`crates/maelstrom-core/src/adapter_manifest.rs` — mind `#[serde(deny_unknown_fields)]`!), `GameAdapterSkeleton.cs`, `tools/adapter_manifest.py`, and `games/minecraft/manifest.json` (`archetype`, dual-axis versioning, `keep_out_semantics`, `ReversibilityTier`, `Unbound`/`Provisional`/`Candidate`/`Verified` slot states) with 1 shared Rust/C#/Python parity fixture.
  - `W1-2` (`PROP-SENSOR-DEFAULT-01` + `PROP-HYSTERESIS-01`): Wire `TryFindTemplateBgra` + Windows OCR defaults into `GameAdapterSkeleton.EvaluateFrame`; add pure-code sRGB→HSV/Lab chroma `MeterROI`, `[0.0, 1.0]` deadband hysteresis + allostasis ($\Delta/\Delta t$) (`crates/maelstrom-core/src/signal_cv.rs`), and <1 ms 8×8 edge-grid pHash (`crates/maelstrom-core/src/state_hash.rs`) with offline PNG/lighting fixtures.
  - `W1-3` (`PROP-ACTUATION-01`): Add `MinimumJerkGenerator` alongside `BezierTrajectoryGenerator` in `crates/maelstrom-core/src/kinematics.rs`; add `SendInputScanCodeBackend` (`KEYEVENTF_SCANCODE` + `EXTENDEDKEY` + relative mouse + pre-lease modifier/IME hygiene + AIMD backoff) behind `RawInputBackend` in `crates/maelstrom-platform/src/safe_input_actuator.rs`; add read-only Minecraft `options.txt` importer; wire explicit opt-in `DesktopInputRuntime` binding path into `JobDeckHost` production sites.
  - `W1-4` (`PROP-PLC-01` + `PROP-WATCHDOG-01`): Lift `CompareOp`/`LadderContact`/`LadderCoil`/`LadderRung`/`RungEvaluationResult` out of `crates/maelstrom-w101/src/spellbook_controller_schema.rs` into `crates/maelstrom-core/src/ladder_logic.rs` (re-exporting in `maelstrom-w101` with zero breaks so `ladder_logic_inspector.rs` becomes game-neutral); extend `dispatch_supervisor.rs` with `Holding` vs `ImplicitlyPaused` (`Suspending`); extend `safety_veto.rs` with `keep_out_semantics` & `Irreversible` confirmation gating; add Windowed Watchdog (`min_ms` + `max_ms`) + 3-strike Circuit Breaker (`windowed_watchdog.rs`) and <1 ms ACH failure matrix (`ach_diagnosis.rs` consuming `PredictionFailureCause` from `predictive_rollout.rs`).
  - `W1-5` (`PROP-INVARIANT-01` + `PROP-SCORE-01`): Extend `tools/replay_scorecard.py` with `--ablate <feature>`, >3σ SPC drift warnings, auto-markdown AARs on watchdog trips, and headless synthetic UI/perturbation fixtures in `tools/tests/test_replay_scorecard.py`.
  - `W1-6` (`PROP-GOV-01`): Add `local_gate.py --audit` to `.github/workflows/ci.yml` and an automated `crates/maelstrom-ffi/src/lib.rs` ↔ `MaelstromRustBridge.cs` `DllImport` export parity check in `tools/local_gate.py`.
- **Wave 2 — Rust Studio Shell, Shadow Mode & CPU Adaptation:**
  - `PROP-RUST-UI-01` (Phase 1 `crates/maelstrom-ide` 4-zone `eframe`/`egui_tiles` Studio + `InputRoll` + Command Palette wired to `JobDeckHost` via `interprocess`), `PROP-SHADOW-01`, `PROP-UI-TX-01`, `PROP-STEER-01`, `PROP-DRIVE-01`, `PROP-COSTING-01`, `PROP-AUDIO-REFLEX-01`, `PROP-CLASSIC-ML-01` (Bandits + `CMA-ES` + `Sequitur` on CPU), `PROP-TRACK-01`.
- **Wave 3 — Native Rust Host Consolidation, WASM Plugins & Storage Funnel:**
  - `PROP-M2M-BUS-01` (`rtrb`/`ArcSwap` + native `rmcp`), `PROP-PLUGIN-WASM-01` (`.wit`/`Extism`), `PROP-REPLAY-IDX-01` (`MCAP` + `LeRobot v3` + SQLite WAL), `PROP-LIFECYCLE-01`, `PROP-QOS-GOV-01`, `PROP-DURABLE-SCHED-01`, `PROP-DAG-RAG-01`, `PROP-BELIEF-01`, `PROP-UX-ONBOARD-01`, `PROP-WIN-EDGE-01`, `PROP-SOAK-01`, `PROP-SEC-01`, `PROP-SUPPLY-01`, `PROP-PHYSICS-01`.
- **Wave 4 — Offline Gym, Organelles & Opt-In Extensions *(Parked Until Waves 1–3 Prove Out)*:**
  - `PROP-ORGANELLE-01` (`Burn` W101 Policy-Value + MCTS, Apache-2.0 `RF-DETR`, Tier-4 Operator SLM), `PROP-DISTILL-01` (Foundry + Bevy capstone), `PROP-MEM-AUTO-01` (opt-in read-only), `PROP-GATE-SFW-01` / `PROP-VAULT-ENC-01` / `PROP-SINK-MATURE-01`, `PROP-COPILOT-01`, `PROP-ORACLE-01`, `PROP-CAPTURE-01`, `PROP-GAMEPAD-01`, `PROP-KILLSWITCH-01`, `PROP-WHOLEGAME-01`.

### C0.5 — 2026-12-01 Register Audit: 84-ID De-Duplication, Trajectory Diagnosis & 4-Tier Max-ROI / Inboarding Funnel

At HEAD `63c7056d`, the register had grown to **84 `PROP-*` entries** while the Rust workspace reached **180 `.rs` source files** (`maelstrom-core` 48, `maelstrom-w101` 52, `maelstrom-platform` 38, `maelstrom-reflex` 17, `maelstrom-fallback` 16, `maelstrom-ide` 8, `maelstrom-ffi` 1) with **20 stale `Status: proposed` entries** whose Rust modules had already landed.

- **Trajectory Gains vs. Cons:**
  - **Gains:** Core Rust kernel, safety leases, WGC/WASAPI/WinRT-OCR, 65-command `RustJobDeckHost`, 31/31 `rmcp` MCP tools, Tier-0 `check_glassbox.py --strict` + `native-policy.toml`, `CandidatePatchSet`, and `AuditChain` are built, tested, and zero-stub (`0` `todo!()`).
  - **Cons / Risks to Correct:** (1) *Horizontal library breadth outpaced vertical onboarding stitch* — adding a new game still chains 6–7 manual commands instead of one `AttachPacket` flow; (2) *Dual-host drift tax* — C# WinForms / 50-cmd `JobDeckHost` / GDI `maelstrom_create_live` and Python `skeleton_autofill.py` coexist alongside newer Rust implementations; (3) *Speculative Wave-4 noise* interleaved with P0 onboarding items.
- **Phase-2 De-Duplication (`84` total IDs → `23` C0-superseded + `18` post-C0 folded children + `28` parked/long-horizon = `15` Active Execution Bundles across Tiers 1–3):**
  - Post-C0 folds (all child IDs preserved in C1–C3 per Rule 4): `PROP-AUTOFILL-01`, `PROP-DEMO-TRACE-BRIDGE-01` & `PROP-KNOWLEDGE-BIND-01` → **`PROP-AUTOFILL-RUST-01`**; `PROP-UX-ONBOARD-01` → **`PROP-ONBOARD-ATTACH-01`** (Studio wizard view); `PROP-LIFECYCLE-01`, `PROP-CAPTURE-01` & `PROP-SETTINGS-01` → **`PROP-ATTACH-01` + `PROP-WIN-EDGE-01` + `PROP-ADAPTER-01`**; `PROP-MENU-GRAPH-01` → **`PROP-UI-TX-01`**; `PROP-AFFORDANCE-01` → **`PROP-FNREQ-01` + `PROP-UI-STATE-01`**; `PROP-CALLOUT-01` → **`PROP-WATCHDOG-01` + `PROP-M2M-BUS-01`**; `PROP-SUPPLY-01` → **`PROP-GLASSBOX-01` + `PROP-GOV-01`**; `PROP-QOS-GOV-01` → **`PROP-SOAK-01`**; `PROP-BELIEF-01`, `PROP-DAG-RAG-01` & `PROP-PHYSICS-01` → core modules landed (`88130cfe`), runtime consumers folded into **`PROP-WATCHDOG-01` / `PROP-UI-TX-01` / `PROP-DRIVE-01`**; `PROP-COPILOT-01`, `PROP-VAULT-ENC-01` & `PROP-SINK-MATURE-01` → parked Wave 4 under **`PROP-SHADOW-01` / `PROP-GATE-SFW-01`**.

| Priority Tier | Surviving Bundle IDs | High-ROI / Inboarding Deliverable | Gate |
| --- | --- | --- | --- |
| **Tier 1 — 1-Command Inboarding Loop *(Built Offline in `f3fe1cf4`..`e1b3261b`)*** | `PROP-ONBOARD-ATTACH-01`, `PROP-AUTOFILL-RUST-01`, `PROP-ATTACH-01` + `PROP-KEYMAP-01` + `PROP-WIN-EDGE-01` | Single `AttachPacket` (`onboard-start/status/stop` across CLI/pipe/MCP/Studio wizard, `dfc8d63c`) → pure-Rust `skeleton_autofill.rs` + `build_knowledge_revision_index` emitting `CandidatePatchSet` (`f3fe1cf4`) → UIPI/DPI/HDR `win_edge_guards.rs`, PE `adapter-pin-fingerprint`, `skeleton_slots` keymap anomaly check, and `WgcOrGdiScreenCapturer` live FFI handle (`e1b3261b`). | Offline Tier-1 suite complete; live Minecraft edition pinning awaits installed target EXE. |
| **Tier 2 — Zero-Code Declarative Adapter Loop *(Built Offline in `9cd65510`..`b3126b3d`)*** | `PROP-ADAPTER-01`, `PROP-FACTS-01` + `PROP-SENSOR-DEFAULT-01` + `PROP-HYSTERESIS-01`, `PROP-FNREQ-01` + `PROP-UI-TX-01` + `PROP-UI-STATE-01`, `PROP-PLC-01` + `PROP-WATCHDOG-01` | `FoveatedSensorSupervisor` (`DeltaVisionGater` + `ContextBudget` + `HysteresisMonitor` allostasis + ZNCC template match, `9cd65510`), `OperationEnvelopeV1` `FunctionRequestRouter` + `NormalizedScreenState` + `MenuGraphSpec` executor (`36375c00`), and `CardScanSupervisor` + blocked-contact dry-run + `WindowedWatchdog`/`ACH`/`BeliefState` bounded escalation across scheduler, pipe, MCP, and Studio (`b3126b3d`). | Offline Rust Tier-2 loop complete; C# skeleton delegate parity & live target soak tracked in Tier 3. |
| **Tier 3 — Host Cutover, Shadow Calibration & Governance Graduation *(Offline `3A..3D-Soak` Built in `b0d2b144`..`1a523496`; Live `WinSta0\Default` Pending Authorization)*** | `PROP-SCORE-01` + `PROP-SHADOW-01` + `PROP-REPLAY-IDX-01` + `PROP-INVARIANT-01`, `PROP-RUST-UI-01` + `PROP-M2M-BUS-01`, `PROP-GOV-01` + `PROP-GLASSBOX-01` + `PROP-SOAK-01` + `PROP-SEC-01`, `PROP-ACTUATION-01` + `PROP-STEER-01` + `PROP-DRIVE-01` + `PROP-LOOK-01` | `ShadowObserver` SQLite bookmarks + `EvidenceChain` queries + Ghost A/B diff (`b0d2b144`), Studio `GameSwitcher`/`ArbiterTelemetry` live pipe sync (`83e15dd2`), blocking CI `--audit` + **100% zero-unwrap/zero-undocumented-unsafe kernel ring** (`3a505c6f`, `6e66735e`), Sovereign `MultiRadixStateFrame` + AI-utility truth gate (`8e2f4042`), and offline Gremlin soak + panic key-release + Win32 RSS/handle monitor (`1a523496`). | Offline `3A..3D-Soak` complete; owner-authorized live `WinSta0\Default` qualification gates WinForms / Python MCP retirement. |
| **Tier 4 — Extensions *(Zero-Dep Runtime Slices Landed in `bb6ececf`; External Crates/Weights Parked)*** | `PROP-DURABLE-SCHED-01`, `PROP-GATE-SFW-01`, `PROP-PLUGIN-WASM-01`, `PROP-DISTILL-01`, `PROP-CLASSIC-ML-01`, `PROP-ORGANELLE-01`, `PROP-MEM-AUTO-01`, `PROP-ORACLE-01`, `PROP-COPILOT-01`, `PROP-WHOLEGAME-01`, `PROP-GAMEPAD-01`, `PROP-KILLSWITCH-01` | Zero-dep `SessionPacingEnvelope`/`MisfirePolicy`/`EDF` + durable `workflow_milestones.json` & unified `F12` Boss-Key (`boss-key-f12` + `LocalOnly` egress check) wired into `DurableOperationScheduler`, `RustJobDeckHost`, and Studio (`bb6ececf`); external crates/weights (`.wit` Foundry, `Burn`/SLM, SQLCipher, mature sinks, gamepad) remain parked. | Zero-dep runtime slices complete (`bb6ececf`); external-crate extensions parked until live `3D` graduation & crate approval. |

### C1 — Runtime and integration

**PROP-ADAPTER-01 — one canonical manifest contract**
- Layer: adapter / schema. Extends `GameAdapterManifest.cs`, `adapter_manifest.rs`, `tools/adapter_manifest.py`, `GameAdapterSkeleton.cs`.
- Intent: one JSON schema is authoritative (`manifest.json`, with optional human-friendly `skeleton.toml` compiled 1:1 to JSON); Rust validates, Python validates offline, C# projects into runtime. Resolve rollback parity between C# and Rust. Structure every workspace around 5 orthogonal blocks (`identity`, `kinematics`, `safety_envelope` with fuzzy/fail-closed `keep_out_semantics`, phase-scoped `semantic_slots` starting `Unbound` → `Provisional` → `Candidate` → `Crystallized`, and `extensions`). Separate shareable immutable `skeleton/` packs (analogous to frozen base weights in `.si`-style cartridges) from git-ignored machine overrides (`local-override.toml`: monitor DPI, HDR, custom keybinds) and managed `store/` (dynamic adaptations + verified skills); enforce **control-vs-data-plane single-writer ownership** (each manifest, calibration file, or SQLite store has exactly one designated writer; readers attach read-only) and **dual sample/example hygiene** (`*.example.json` for human documentation vs CI-schema-enforced `*.sample.json` fixtures); version packs on two axes (`engine_compat` SemVer + read-only `game_build_fingerprint`) so a game patch automatically downgrades affected `Verified` cards to `NeedsRecheck` and triggers a fast dry-run/SPC drift check.
- Evidence gate: same JSON produces identical verified binding, last-known-good and dependent-card result across all three implementations.
- Duplication: overlaps `PROP-WATCHDOG-01` only in schema-version handling; do not merge.
- Status: audited; partially built.

**PROP-ATTACH-01 — target identity & pinned build fingerprint for non-W101 adapters**
- Layer: adapter / platform. Extends `crates/maelstrom-core/src/adapter_manifest.rs` (`validate_live_qualification_ready`), `crates/maelstrom-platform/src/client_probe.rs` & `games/minecraft/manifest.json`.
- Intent: replace `game_build_fingerprint: "auto"` with a pinned executable/edition fingerprint, window predicate, SHA-256 digest, and freshness check before any live qualification (`W101` exception does not cover Minecraft). Candidate crate (design note first, zero `Cargo.toml` edits yet): `pelite` `0.10.0` (zero-allocation pure-Rust PE parser for read-only executable header/version-resource fingerprinting in `client_probe.rs`/`client_preflight.rs`).
- Evidence gate: `AdapterManifest` refuses live qualification when `game_build_fingerprint` is `"auto"` or unverified.
- Status: implementing (`validate_live_qualification_ready` in `91979bbd`, PE `pin_manifest_from_executable` + `adapter-pin-fingerprint` in `e1b3261b`, and live Bedrock `Minecraft.Windows.exe` SHA-256 `9138ed5c5a213c3de891f56693542c6de1f5258b04fac4889ac37233785a700e` pinned & verified in `619f1ee3` / `06229d5c`).

**PROP-FACTS-01 — adapter-supplied fact catalog & inherited skill resolver**
- Layer: adapter / core. Extends `crates/maelstrom-core/src/adapter_manifest.rs` (`build_fact_definitions`, `resolve_inherited_skills`), `crates/maelstrom-platform/src/adapter_sensors.rs`, & `crates/maelstrom-platform/src/mcp_host.rs`.
- Intent: map `inherits_skills` (`skill.locomotion.wasd3d`, `skill.hud.ocr_prompts`, `skill.hud.bar_gauges`, `skill.ui.slot_grid`) to concrete Rust providers and register adapter-supplied `provides_data` fact definitions (`vital.health_ratio`, `vital.hunger_ratio`, `hud.prompt_text`) without W101-only hardcoding. Enforce an explicit per-tick **Context Budget** (`max_facts_per_tick`, `max_roi_reads_per_tick`, freshness window, and mandatory provenance hash on borrowed facts inside `data_hub.rs` / `data_service.rs`). Candidate crate (design note / parity fixture first, zero `Cargo.toml` edits yet): `imageproc` `0.27.0` (pure-Rust ROI normalization, morphology, and thresholding in `adapter_sensors.rs`/`maelstrom-reflex`, preferred over `opencv`).
- Evidence gate: `inspect_workspace` returns resolved skill providers and typed fact definitions; unknown skills fail closed.
- Status: implementing (Rust core/MCP + `adapter_sensors.rs` BGRA evaluator + `FoveatedSensorSupervisor` under `DeltaVisionGater` & `ContextBudget` landed through `9cd65510`; live WGC frame soak pending).

**PROP-KEYMAP-01 — archetype default keymap & canonical token normalization**
- Layer: adapter / actuation. Extends `crates/maelstrom-core/src/adapter_manifest.rs` (`normalize_input_token`, `archetype_default_keymap`) & `crates/maelstrom-platform/src/safe_input_actuator.rs` (`dispatch_verified_manifest_action`).
- Intent: ship a complete `Candidate` default intent table for `3d-action` (`W/S/A/D`, `Space`, `LShift`, `LCtrl`, `Q`, `E`, `1..9`, `Esc`, `T`, mouse buttons) and normalize numeric tokens (`"87"` → `"W"`, `"2"` → `"MOUSE_RIGHT"`). Note: `games/minecraft/manifest.json` currently lists `Sprint` as `Key: 162` (`LCtrl`) and `Sneak` as `Key: 160` (`LShift`); keep both `Candidate` and verify against pinned edition before promotion.
- Evidence gate: unit tests verify token normalization, 23-intent `3d-action` defaults, and fail-closed `Candidate` rejection on `dispatch_verified_manifest_action`.
- Status: implementing (Rust core + actuator dispatch + `skeleton_slots` `Sprint`/`Sneak` anomaly detection landed through `e1b3261b`; live edition verification pending).

**PROP-LOOK-01 — relative-mouse `TurnCamera` intent**
- Layer: actuation / steering. Extends `crates/maelstrom-core/src/adapter_manifest.rs` (`CanonicalInputTrigger::RelativeMouseDelta`) & `crates/maelstrom-platform/src/safe_input_actuator.rs` (`post_relative_mouse_delta`, `dispatch_relative_look`).
- Intent: route `TurnCamera` intents through relative mouse delta (`SendInput` relative `MOUSEEVENTF_MOVE`) rather than A/D key pulses when pointer-lock is active.
- Evidence gate: deterministic cursor-lock guard prevents camera spin on absolute-cursor fallback.
- Status: implementing (`RelativeMouseDelta` + `SendInput` relative `MOUSEEVENTF_MOVE` + `dispatch_relative_look` + `CursorLockGuard` + `actuate-relative-look` + `steer-relative-look` steering-error wiring landed in `91979bbd`/`1efa4c36`; live pointer-lock soak pending).

**PROP-FNREQ-01 — typed function requests from cards to capabilities**
- Layer: cards / routing. Extends `JobCardSpec` (`DataRequests` already exists), `MaelstromCapabilityRouter`, `CapabilityRequest`, and `GameAdapterSkeleton` `<game>.resolve-action`.
- Intent: cards request a semantic function by name with explicit parameters, preconditions, a postcondition and a budget: `{ intent, params, preconditions, postcondition, budget }`, wrapped in a canonical **Operation Envelope v1** (`correlation_id`, `causation_id`, `idempotency_key`, plus explicit `Deprecation`/`Sunset` contract-compatibility metadata when retiring legacy command aliases). The router resolves a provider; the binding registry resolves the concrete trigger; the scheduler owns dispatch. Cards never name key codes or call input directly.
- Evidence gate: offline replay shows a request resolving to exactly one provider, a rejected request when preconditions fail, idempotent deduplication on repeated `idempotency_key`, and a receipt that does not claim an unverified outcome.
- Duplication: related to `PROP-PLC-01` `GoalIntent`; do not create a second intent stack. Uses `PROP-FACTS-01` fact definitions for preconditions and `PROP-ACTUATION-01` for dispatch.
- Status: implementing (`OperationEnvelopeV1`, `TypedFunctionRequest`, `FunctionRequestRouter` with idempotency + preconditions + `admissible_intents`, `fn-request-eval`, and MCP `evaluate_function_request` landed in `36375c00`; C# `JobCardSpec` parity pending).

**PROP-CALLOUT-01 — typed callout bus for decoupled escalation**
- Layer: events / control-flow. Extends `PROP-WATCHDOG-01`, `PROP-M2M-BUS-01`, and `PROP-NEURAL-VLM-01`.
- Intent: define a semantic callout such as `escalation.request` carrying `{ cardId, reason, keyframeRef, validNextCardIds }` and returning a strict two-step structured response (`{ state_estimate, selected_card_id, expected_postcondition }` — explicit state estimation before transition modeling, never raw keys or coordinates). Cards and watchdogs emit it; subscribers—overlay, recorder, replay scorecard or a VLM provider—consume it. No caller imports a specific subscriber.
- Evidence gate: replay shows emit/subscribe decoupling, bounded subscriber failure, and deterministic fallback to a safe card on unknown ID or timeout.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-WATCHDOG-01` + `PROP-M2M-BUS-01`** — rides `PROP-M2M-BUS-01` as the escalation event payload of `PROP-WATCHDOG-01`.
- Status: folded into `PROP-WATCHDOG-01` + `PROP-M2M-BUS-01` (2026-12-01 audit).

**PROP-SKILLREG-01 — skill resolver registry**
- Layer: adapter / registry. Extends `inherits_skills` parsing in `GameAdapterSkeleton.cs`, `GameAdapterManifest.cs`, and `crates/maelstrom-core/src/adapter_manifest.rs` (`resolve_inherited_skills`).
- Intent: replace skill strings with registry entries mapping `skill.locomotion.wasd3d`, `skill.hud.ocr_prompts`, `skill.hud.bar_gauges`, `skill.ui.slot_grid` to concrete providers, with unknown skills failing closed.
- Evidence gate: `adapter-inspect` resolves each declared skill to a provider; an unknown skill blocks qualification.
- Duplication: **MERGE CANDIDATE / superseded_by `PROP-FACTS-01`** — that epic already owns inherited-skill resolution and typed fact definitions. Keep this ID only as the registry-mechanism note; do not build a second resolver.
- Status: parked under `PROP-FACTS-01`.

**PROP-ACTUATION-01 — bind a real DesktopInputRuntime in production**
- Layer: actuation. Extends `JobDeckHost.cs`, `crates/maelstrom-platform/src/{safe_input_actuator.rs,leaf_executor.rs,deck_pipe_server.rs}`, and CLI/tray harness entry points.
- Intent: remove the remaining fail-closed gap by binding an explicit verified transport at production call sites, while preserving lease, focus, countdown, cleanup and takeover. This also covers the skeleton glue gaps found in the Minecraft attach review: `GameAdapterSkeleton.BuildJobRoutines` defaults to a no-op leaf executor, and `GameAdapterRegistry.Select` calls `AttachToHost` without a frame source, so generated decks and fact readers are inert until those two delegates are bound.
- Evidence gate: offline receipt distinguishes simulated / rejected / dispatched / verified; no live claim without fresh owner scope.
- Duplication: none; do not reimplement the scheduler or lease.
- Status: implementing (`SendInputScanCodeBackend`, `dispatch_verified_manifest_action`, `leaf_executor.rs`, opt-in `--live-input` on C# `--deck-host`, `RustJobDeckHost` `actuate-*`, and C# `GameAdapterRegistry.Select` / `GameAdapterSkeleton` delegate forwarding landed in `147ee9a8`/`36a84009`; authorized live loop qualification pending).

**PROP-GOV-01 — gate stamps, CI audit & cold-handoff discipline**
- Layer: governance. Extends `.github/workflows/ci.yml`, `tools/local_gate.py`, `tools/check_claim_evidence.py`, `docs/coordination/claims.json`.
- Intent: add `local_gate.py --audit` to CI, clear the four unstamped commits, enforce explicit gap dispositions (`Ready | Blocked | Rejected`), promotion-readiness checklists, and unambiguous terminal run outcomes (`complete | hard_block | cancelled` — never silent partial exits) alongside independent cold-handoff checks inside `check_claim_evidence.py` (no second register or tracker — absorbs `PROP-HANDOFF-01` and `PROP-GAP-DISPOSITION-01` notes), and graduate Rust replacements via shadow/parity before retiring legacy C#/Python paths (see `AGENTS.md`).
- Evidence gate: `--audit` passes at HEAD; CI covers `maelstrom/*` with the same stamp rule; `check_claim_evidence.py --strict` passes.
- Duplication: none.
- Status: implementing (blocking `local_gate.py --audit` in CI with frozen 40-char SHA exemptions for the 4 historical commits + Rust-first `PRODUCT.md`/`INDEX.md` sync landed in `3a505c6f`; legacy retirement gated on live `3D` sign-off).

**PROP-GLASSBOX-01 — mechanical GlassBox profiles, annotations, dependency direction & ratchets**
- Layer: governance / Rust architecture. Extends `AGENTS.md`, crate `Cargo.toml` manifests, `native-policy.toml`, `tools/local_gate.py`, `tools/check_glassbox.py`, and `tools/glassbox_baseline.json`.
- Intent: turn GlassBox prose standards into deterministic AST/manifest enforcement modeled on `aaroneous` `CRATIFY_SPEC` + `native-policy.toml`: (1) declare `[package.metadata.maelstrom] profile = "kernel" | "control" | "presentation"` on every workspace crate and enforce exact-set ratcheting against any dependency edge from a stricter ring to a looser ring (`kernel < control < presentation < tools/`); (2) audit native C/`links`/build-tool crates (`khronos-egl`, `libsqlite3-sys`, `ort-sys`, `wasmtime*`) against `native-policy.toml` so `kernel` crates stay 100% pure Rust; (3) enforce `0` `todo!()`/`unimplemented!()`, `/// hot_path` no-heap/no-lock/no-clone/no-unwrap verification inside tagged scan-loop functions, and a monotonically non-increasing `tools/glassbox_baseline.json` ratchet for non-test `.unwrap()/.expect()` (escape hatch: `// INFALLIBLE:`), undocumented `unsafe` (`// SAFETY:` / `/// # Safety`), and ambient clock/env/thread-spawn calls as a Tier-0 preflight before `cargo`; (4) apply the 4-vector Dependency Admission Rubric (`alloc`, `ambient`, `abi`, `safety` `0–4` → `Admit | Admit with conditions | Extract pattern | Reject`) before any new `Cargo.toml` dependency. Consolidates `PROP-GLASSBOX-PROFILE-01`, `PROP-GLASSBOX-ANNOTATION-01`, `PROP-GLASSBOX-RATCHET-01`, and `PROP-HOTPATH-MARK-01` into one mechanism.
- Evidence gate: `python tools/check_glassbox.py --strict` passes across all workspace crates, unit tests in `tools/tests/test_check_glassbox.py` pass, and regressions fail `local_gate.py` at Tier 0 ahead of `cargo`.
- Duplication: pairs with `PROP-SUPPLY-01` (license/vulnerability/weights hygiene) without duplicating it.
- Status: released (`f4116755`, `484c5990`, `3a505c6f`, `6e66735e`, `890c6193`: crate profiles, `native-policy.toml`, Tier-0 `local_gate.py` preflight, `/// hot_path`, and **100% of all 8 workspace crates** ratcheted to `unwrap_expect=0` & `undocumented_unsafe=0` in `tools/glassbox_baseline.json`).

**PROP-SCORE-01 — replay scorecard as advisory gate**
- Layer: evidence. Extends `tools/replay_scorecard.py`, `crates/maelstrom-core/src/decision_record.rs`, and `crates/maelstrom-platform/src/replay_index.rs`.
- Intent: attach as an advisory checker first, with unlabeled cases unscored; no CI/live authority. Add `--ablate <feature>` single-component ablation runs, **Differential "Ghost Racing" Replay** (side-by-side Baseline vs Candidate A/B overlays on the same `MCAP` trace in Studio's viewport and `InputRoll`), auto-generated markdown After-Action Reviews (AARs) on watchdog trips, persisted **`EvidenceChain`** links (`observation -> fact -> proposal -> receipt -> outcome` DAG edges on `DecisionRecord` & SQLite WAL `ReplayIndexStore`) making `5W1H+BDA` SQL-queryable, and lightweight **Statistical Process Control (SPC)** drift monitoring (>3σ Calibration Drift Warning on OCR confidence, `FlowROI`, and latency before patches silently break decks).
- Evidence gate: labeled coverage rules; no unlabeled report passes as scored; `EvidenceChain` round-trip & SQL query tests pass.
- Duplication: overlaps `PROP-WATCHDOG-01` evidence gates; keep scorecard as measurement, watchdog as runtime.
- Status: implementing (`replay_scorecard.py` CI baseline gate in `0d8ba5b4`, plus `EvidenceChain` SQLite/MCP queries, `--compare-baseline` Ghost Racing A/B diff, `--audit-chain` SHA-256 verification, and Studio `InputRoll` A/B diff in `b0d2b144`).

**PROP-WHOLEGAME-01 — whole-game orchestration wiring**
- Layer: host. Extends `W101WholeGameHostAdapter.cs`, `W101WholeGameConductor.cs`, `W101AccountScheduleRunner.cs`.
- Intent: bind existing composers into host/CLI only after actuation and adapter contracts are settled.
- Evidence gate: offline composition replay before any live command.
- Duplication: must not bypass `PROP-ACTUATION-01`.
- Status: parked pending contracts.

**PROP-EMULATION-01 — swappable Actuator Profile for player emulation & cursor-capture mode**
- Layer: actuation. Extends `DesktopInputActuator` / `SafeInputActuator` (`crates/maelstrom-platform/src/safe_input_actuator.rs`) behind `PROP-ACTUATION-01`.
- Intent: keep core logic deterministic while isolating environment-sensitive player emulation—specifically **Minimum-Jerk Trajectories (MJT)** (`x(t) = x0 + (xf - x0)(10s^3 - 15s^4 + 6s^5)` with Fitts's-law corrective sub-movements instead of raw Bezier/Perlin curves), **TCP-style AIMD input backpressure** (dynamically backing off input cadence when FPS dips or UI transitions lag instead of flooding the OS queue), bounded cadence/jitter distributions, machine-speed vs human-paced profiles—and explicit `AbsoluteCursor` vs `RelativeMouse` (pointer-lock detection via cursor-clip/center state) at the actuator boundary.
- Evidence gate: deterministic replay of raw-speed vs human-paced profiles under the same `GameInputLease`; cursor-lock mismatch fails closed instead of spinning 3D camera.
- Duplication: extends `PROP-ACTUATION-01`; must not create a second input owner or bypass `SchedulerActuationSeam`.
- Status: superseded. (superseded_by: PROP-ACTUATION-01 — merged in C0 triage)

**PROP-UI-TX-01 — game-neutral modal UI transaction engine**
- Layer: control-flow / cards. Extends `crates/maelstrom-core/src/ui_transaction.rs`, `GameAdapterSkeleton.cs`, `SubDeckOperation.cs`, `MaelstromDesktopSensors.cs`.
- Intent: unify 2D menu/dialog/inventory traversal (`open -> StateROI/OcrROI confirm -> target click/type -> verify delta -> close`) across desktop apps, W101 menus, and Minecraft inventories instead of per-game modal code. Absorbs `PROP-MENU-GRAPH-01` declarative menu-topology JSON as its input schema.
- Evidence gate: offline replay across at least two environments (e.g., W101 modal + Minecraft inventory/desktop dialog fixture) verifying post-condition commit and retry bounds.
- Duplication: consolidates patterns in `W101MenuRecognition.cs` / `W101FairgroundsClose.cs`; reuses `PROP-WATCHDOG-01` retry bounds.
- Status: implementing (`UiTransactionMachine` in `e5ca68e6`, plus declarative `MenuGraphSpec`, Dijkstra `plan_menu_path`, `execute_menu_path_with_observations`, and `ui-menu-traverse` across W101 + Minecraft graphs in `36375c00`; C# retired `ad62e004`; live menu qualification open).

**PROP-HYSTERESIS-01 — generic threshold, hysteresis & allostasis monitor for `MeterROI` facts**
- Layer: perception / rules. Extends `crates/maelstrom-core/src/signal_cv.rs`, `JobDeckRules` / `MaelstromDataHub.cs` and `GameAdapterSkeleton.cs`.
- Intent: first-class `[0.0, 1.0]` band evaluation (`trigger_below` / `reset_above` + dwell) plus **allostasis** ($\Delta / \Delta t$ first-derivative prediction) so health, mana, hunger, and progress-bar routines act ahead of rapid drops without chattering or duplicating threshold logic per game.
- Evidence gate: unit tests verifying state retention inside the deadband across noisy synthetic meter sequences.
- Duplication: none; amends existing `JobCondition` / `JobDeckRules` evaluation.
- Status: released (`DeadbandHysteresis`, `AllostasisTracker`, and `CV`/`Gate` primitives in `0ad07d48` wired into `FoveatedSensorSupervisor` per-tick `HysteresisMonitor` allostasis gates in `9cd65510`).

**PROP-SENSOR-DEFAULT-01 — default OCR and template-match readers in `GameAdapterSkeleton`**
- Layer: perception / adapter. Extends `GameAdapterSkeleton.cs`, `MaelstromRustBridge.cs` (`TryFindTemplateBgra`), `crates/maelstrom-core/src/delta_vision.rs`, local Windows OCR, and `ort` (ONNX Runtime already in Cargo workspace).
- Intent: wire local Windows OCR, optional classic PaddleOCR (`PP-OCRv5` via Rust `ort` on cropped `MaelstromRoiSpec` regions), and `MaelstromRustBridge.TryFindTemplateBgra` as default readers for `ocr_region` and `template_match` in `GameAdapterSkeleton.EvaluateFrame`, so adapters need zero custom C# sensor code. Add **Active Foveated Capture ("Attention Saccades")** backed by `DeltaVisionGater` (zero-alloc 16×16 `[u64; 4]` bitmask sector hysteresis in `delta_vision.rs`) plus peripheral `FlowROI`/`pHash` at 60 Hz so high-res OCR or `RF-DETR` runs only on changed or active-Card ROIs.
- Evidence gate: offline PNG fixture tests for `bar_gauge`, `ocr_region`, and `template_match` across `minecraft-gui` and `height-ratio` scales; `DeltaVisionGater` static-sleep / quadrant-wake unit tests pass.
- Duplication: reuses `MaelstromRustBridge.TryFindTemplateBgra` and `MaelstromDesktopSensors`; do not add a second OCR/template engine.
- Status: implementing (`DeltaVisionGater` in `484c5990` + `FoveatedSensorSupervisor`, `find_template_bgra`, and `register-sensor-template` wired into `RustJobDeckHost` in `9cd65510`; C# retired `ad62e004`; optional `PP-OCRv5` weights parked).

**PROP-DISTILL-01 — Demonstration-to-Skeleton distiller & 3-level continual distillation**
- Layer: onboarding / learning. Extends `MaelstromSessionRecorder.cs`, `AdapterSkeletonForm.cs`, `GameAdapterSkeleton.cs`, `crates/maelstrom-core/src/{mimicry.rs,virtual_patch.rs}`.
- Intent: implement 3-level continual distillation: (1) zero-ML promotion of 30-second human `(frame, input, audio)` demos, `PROP-SHADOW-01` disagreements, and verified VLM rescues into `Candidate` `MaelstromRoiSpec` crops, `skeleton_slots`, and `SubDeck`s for explicit `Promote Verified` (`PROP-AUTOFILL-RUST-01` executes Level 1 in Tier 1); (2) auto-funnel failed watchdog + recovery traces into an offline dataset; (3) offline privileged-teacher distillation (e.g., Bedrock server oracle -> tiny student ONNX/JEPA heads) gated by `tools/replay_scorecard.py` (parked Tier 4).
- Evidence gate: offline replay of distilled `Candidate` pack matches recorded post-conditions before promotion; never auto-promotes to `Verified`.
- Duplication: reuses `MaelstromSessionRecorder` and `mimicry.rs`; must not create a second recorder.
- Status: implementing (Level-1 building blocks in `mimicry.rs`, `virtual_patch.rs`, and `tools/skeleton_autofill.py`; Level-1 canonical completion tracked in `PROP-AUTOFILL-RUST-01`, Levels 2–3 parked Tier 4).

**PROP-COPILOT-01 — Shared-Autonomy Co-Pilot tier**
- Layer: scheduler / HMI. Extends `OperationScheduler.cs`, `MaelstromHostLifecycle.cs`, `OverlayHudForm.cs`, `GameInputLease`.
- Intent: add an explicit `CoPilot` assist tier between `Observe` and `Play` (inspired by PX4 / medical shared autonomy): operator steers `WASD`/aim while Maelstrom runs background `MeterROI` + `PROP-HYSTERESIS-01` / `AudioCue` reflexes and renders `OverlayHudForm` guidance, yielding immediately on any user override.
- Evidence gate: offline arbitration tests proving instant user-override precedence and zero conflict with `SAFE`/`NORMAL` resume rules.
- Duplication: extends existing `GameInputLease` and `MaelstromHostLifecycle`; no parallel scheduler.
- Status: parked (Tier 4; defer until `PROP-SHADOW-01` `Observe` calibration and Tier 1–2 single-owner `Play` loops graduate).

**PROP-AUDIO-REFLEX-01 — audio-first anticipatory reflexes ("Sonar")**
- Layer: perception / reflex. Extends `ProcessAudioCapture.cs`, `crates/maelstrom-w101/src/audio_cue.rs`, `crates/maelstrom-reflex/src/audio_reflex.rs`, and `crates/maelstrom-platform/src/wasapi_loopback.rs`.
- Intent: detect pre-visual acoustic cues via per-app WASAPI loopback + short-time FFT/MFCC fingerprinting (Minecraft creeper fuse, bow draw, incoming hit, fishing splash, 360° off-screen threats in *The Isle*/*Skyrim*, and Windows OS error chimes confirming failed clicks) 100–300 ms before visual state changes, feeding `MaelstromDataHub` and `PROP-COPILOT-01` / `PROP-WATCHDOG-01`.
- Evidence gate: offline WAV fixture precision/recall tests matching existing `GAME_AUDIO_CUES.md` bounds.
- Duplication: extends `audio_cue.rs`; no microphone or desktop-mix fallback.
- Status: implementing (`WasapiLoopbackPump`, `ProcessAudioRing`, `goertzel_cue_energy`, `audio_reflex.rs`, and multi-game synthetic PCM16 WAV cue-pack fixtures landed; live WASAPI target soak pending).

**PROP-SPATIAL-01 — pluggable spatial providers under `NavigationConductor`**
- Layer: navigation. Extends `crates/maelstrom-w101/src/navigation_conductor.rs`, `MaelstromNavigation/src/planner.rs`, `GameAdapterSkeleton.cs`.
- Intent: keep one `PlannedNavigationLeg` + `SteeringCommand` contract while letting each game adapter plug in its own spatial provider (`zone.nav` 2D corridors for W101, 3D voxel/costmap for Minecraft, cell/navmesh graph for Skyrim/FNV).
- Evidence gate: multi-environment offline routing tests across W101 and synthetic 3D/cell graphs.
- Duplication: wraps `MaelstromNavigation`; does not fork `PurePursuit`.
- Status: superseded. (superseded_by: PROP-COSTING-01 — merged in C0 triage)

**PROP-UIA-DESKTOP-01 — hybrid UIA + vision for Windows desktop adapters**
- Layer: desktop perception. Extends `GameAdapterSkeleton.cs` and desktop adapter hooks (inspired by Microsoft `UFO²`).
- Intent: query Windows UI Automation (UIA) element trees first for native Windows apps (faster and more reliable than pixel OCR), falling back to `MaelstromRoiSpec` + OCR/template matching for custom-rendered apps and games.
- Evidence gate: offline/synthetic Windows UIA tree + fallback ROI fixture tests.
- Duplication: extends `GameAdapterSkeleton` `adapter_hook` sensor kind; keeps `MaelstromRoiSpec` fallback.
- Status: superseded. (superseded_by: PROP-SENSOR-DEFAULT-01 — merged in C0 triage)

**PROP-KNOWLEDGE-INGEST-01 — offline wiki & guide knowledge compiler**
- Layer: offline tooling only. Extends `tools/` (inspired by `Local Deep Research` / `GPT Researcher` via MCP).
- Intent: compile game wikis, crafting trees, quest prerequisites, and boss tables into static local JSON knowledge packs under `games/<id>/` strictly as an offline build/prep step—never invoked during live gameplay.
- Evidence gate: schema-validated JSON pack output with source provenance; zero live network calls from runtime host.
- Duplication: feeds existing `GameAdapterSkeleton` / `combat_knowledge.json` / `world_topology.json`.
- Status: superseded. (superseded_by: PROP-DISTILL-01 — merged in C0 triage)

**PROP-PLC-01 — Glass-Box PLC Card & Steward Contract**
- Layer: cards / UI / scheduler. Extends `JobDeck.cs`, `JobDeckForm.cs`, `AdapterSkeletonForm.cs`, `OperationScheduler.cs`, `crates/maelstrom-core/src/{dispatch_supervisor.rs,scan_machine.rs}`, `games/*/decks.json`.
- Intent: guarantee every Job Card is composed strictly of 5 user-inspectable, user-editable PLC primitives (Contacts/Preconditions, Coils/Verified Actions or SubDecks, Timers/Watchdogs, Interlocks/Lease, Post-Condition Verify), with Steward 5W1H+BDA receipts explaining the exact blocked contact or committed delta. Map `Nominal` / `Degraded` / `SafeHold` operational states with hysteresis deadbands cleanly onto existing `DispatchState` (`Running` / `Slow|ImplicitlyPaused` / `Holding|ExplicitlyPaused`) rather than introducing a parallel mode enum (`PROP-MODE-TRIPLE-01` folded here). Enforce the strict `IEC 61131-3` **3-Phase Scan Cycle** (`Read Input Image Table → Execute Logic → Atomic Output Image Flush`) via double-buffered commit-or-rollback `ScanMachine<R>` (`crates/maelstrom-core/src/scan_machine.rs`) for atomic, replay-deterministic ticks, **SFC Action Qualifiers** (`N` non-stored, `P` rising-edge pulse, `L` time-limited hold cap, `D` debounce delay, `S`/`R` latch/reset), and **two-stage verification** for macro/city-builder games (*Tropico*): immediate action post-condition before releasing `GameInputLease` plus delayed-horizon KPI tracking (`MeterROI`/`OcrROI` trend over N minutes).
- Evidence gate: UI rung editor dry-runs any user-edited card against a recorded frame/trace and surfaces exact blocked-contact diagnostics; `ScanMachine<R>` rollback-on-error unit tests pass.
- Duplication: extends `JobDeckForm` and `SubDeckOperation`; must not introduce opaque hardcoded routines.
- Status: released (`DispatchSupervisor` PackML `Holding`/`Suspending` in `9b40a024`, double-buffered `ScanMachine<R>` in `484c5990`, and `CardScanSupervisor` + `dry_run_rungs_against_tags` + Studio `LadderLogicInspector` blocked-contact diagnostics in `b3126b3d`).

**PROP-ABI-GATE-01 — FFI ABI signature guard & cross-language schema parity**
- Layer: CI / FFI / schema. Extends `crates/maelstrom-ffi/`, `MaelstromRustBridge.cs`, `tools/local_gate.py`.
- Intent: verify `maelstrom_ffi.dll` exports/struct layouts match `DllImport` declarations and run one shared JSON corpus through Rust (`adapter_manifest.rs`), Python (`adapter_manifest.py`), and C# (`GameAdapterSkeleton`) to prevent silent drift.
- Evidence gate: `local_gate.py` fails on FFI signature mismatch or cross-language manifest divergence.
- Duplication: extends `PROP-ADAPTER-01` and `tools/local_gate.py`.
- Status: superseded. (superseded_by: PROP-ADAPTER-01 — merged in C0 triage)

**PROP-WIN-EDGE-01 — Windows 11 display & privilege guards**
- Layer: OS / capture / actuation. Extends `CaptureProvider.cs`, `W101LifecycleAdapter.cs`, `crates/maelstrom-platform/src/{client_preflight.rs,wgc_capture.rs,session_lifecycle.rs}`.
- Intent: detect per-monitor HDR (`FP16` -> SDR tonemap) so `MeterROI`/templates stay valid under Windows HDR, detect elevated (Admin) target windows at attach time (UIPI check so `SendInput` never silently drops), handle D3D11 device-lost/resize capture-pool recreation cleanly, and cut over `maelstrom_create_live` from GDI `WinScreenCapturer` to `wgc_capture.rs` (`PROP-CAPTURE-01` and `PROP-LIFECYCLE-01` HWND rebind consolidated here). (`PerMonitorV2` is already enabled in `Program.cs`).
- Evidence gate: synthetic HDR/elevation/resize test harness verifying clear diagnostic errors and clean capture-pool recovery.
- Duplication: extends existing `CaptureProvider` and `SafeInputActuator`; absorbs remaining `PROP-LIFECYCLE-01` and `PROP-CAPTURE-01` OS-edge items.
- Status: implementing (`win_edge_guards.rs` UIPI/DPI/HDR + `FP16->BGRA8` tonemap and `WgcOrGdiScreenCapturer` `maelstrom_create_live` cutover landed in `e1b3261b`; live HDR/fullscreen soak pending).

**PROP-SUPPLY-01 — supply-chain hygiene, `unsafe` quarantine & model manifest**
- Layer: build / security. Extends `native-policy.toml`, `tools/check_glassbox.py`, `crates/maelstrom-core/`, `MaelstromNavigation/`, `.github/workflows/ci.yml`, `models.lock.json`.
- Intent: enforce `#![forbid(unsafe_code)]` on pure-logic crates (`maelstrom-core`, `MaelstromNavigation`), audit native C/`links` crates via `native-policy.toml`, run `cargo deny check` / `cargo audit` in CI, and keep binary ONNX weights out of git via a SHA-256-verified `models.lock.json` bootstrap.
- Evidence gate: `check_glassbox.py --strict` + `native-policy.toml` pass; `cargo deny` + `cargo audit` clean in CI.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-GLASSBOX-01` + `PROP-GOV-01`** (`native-policy.toml` & `unsafe` ratchets live in `PROP-GLASSBOX-01`; CI `cargo deny`/`audit` & `models.lock.json` live in `PROP-GOV-01`).
- Status: folded into `PROP-GLASSBOX-01` + `PROP-GOV-01` (`native-policy.toml` landed in `484c5990`; `deny.toml` + CI `cargo-deny` landed in `7b5388d6`).

**PROP-SOAK-01 — multi-hour soak, panic-safe key release & flight recorder**
- Layer: reliability. Extends `GameInputLease`, `crates/maelstrom-platform/src/{safe_input_actuator.rs,audit_chain.rs}`, `crates/maelstrom-core/src/repro_bundle.rs`, `MaelstromSessionRecorder.cs`.
- Intent: add a panic hook/`Drop` guard that unconditionally releases all held keys/buttons on crash, keep a 30–60 s in-memory `tracing` ring buffer dumped automatically on watchdog trip/panic, persist a tamper-evident **SHA-256 hash-chained session audit log** (`audit_chain.rs`: OS byte-0 `.lock` single-writer `.audit.jsonl` + `<log>.tip` anchor verified from `AUDIT_CHAIN_GENESIS`), enforce explicit **telemetry stream start/stop lifecycle bounds** and **redacted-by-default repro bundle exports** (`maelstrom bugreport` / Studio 1-click "Freeze & Snapshot" packaging the last 10 s `MCAP` ring slice, `ContextSnapshot`, `SessionAnchor`, `pack.toml`, `ACH` table, and redacted `5W1H+BDA` log into one offline regression fixture), and run 4–8 hr sandbox soak tests tracking RSS and GDI/User handle counts.
- Evidence gate: simulated panic releases held keys; `verify_audit_chain` catches mid-log edits, sequence gaps, truncated lines, and `.tip` divergence; 4-hour sandbox soak shows flat RSS and handle counts.
- Duplication: extends `GameInputLease` cleanup verification and `MaelstromSessionRecorder`.
- Status: implementing (`ReproBundle` in `22c84998`, OS-locked SHA-256 `audit_chain.rs` in `63c7056d`, and offline `soak_harness.rs` Gremlin soak + `catch_unwind` panic key-release + zero-idle wakeup + Win32 RSS/GDI/USER handle monitor in `1a523496`; multi-hour live-window soak pending).

**PROP-SEC-01 — indirect prompt-injection, MCP least-privilege & replay PII hygiene**
- Layer: security / privacy. Extends `crates/maelstrom-core/src/permission_floor.rs`, `crates/maelstrom-platform/src/mcp_host.rs`, `tools/maelstrom_mcp_server.py`, `MaelstromSessionRecorder.cs`, `PROP-NEURAL-VLM-01`.
- Intent: enforce `#[serde(deny_unknown_fields)]` and size bounds on external schemas, never interpolate OCR/screen text into shell commands or paths, enforce caller-bound least-privilege tool scopes (`McpToolPrivilege::{Observe, Propose, Actuate}` on `MaelstromMcpServer`) plus an immutable **`PermissionPolicy` floor** (`FLOOR_DENIED_ACTIONS` that runtime overrides can never re-enable + `Deny > Ask > Allow` lattice in `permission_floor.rs`), default to target-window-only capture with redacted-by-default telemetry exports, add a local replay retention/auto-purge policy, and enforce a **LAN Trust Boundary** (mTLS or WireGuard + SHA-256 artifact signature verification) between the Windows runtime and any LAN Offline Gym / Tier-4 SLM node so no unauthenticated peer can inject a `CardId` or unsigned `.wasm`/ONNX artifact.
- Evidence gate: adversarial OCR-injection strings, unknown-field payloads, floor-denied actions, and out-of-scope MCP tool calls rejected by tests.
- Duplication: reinforces `PROP-WATCHDOG-01` allowlist and existing `PRIVATE_BRANCH` exclusions in `w101_ui_tree.py`.
- Status: implementing (`McpToolPrivilege` ceiling in `3af3e274`, immutable `PermissionPolicy`/`FLOOR_DENIED_ACTIONS` in `484c5990`, and `repro_bundle.rs` PII/secret redaction scrubber + `replay_index.rs` TTL auto-purge preserving pinned golden fixtures landed; multi-host LAN mTLS remains parked until multi-host mesh).

**PROP-COSTING-01 — Valhalla-style dynamic runtime edge costing & stigmergic impedance**
- Layer: navigation / routing. Extends `MaelstromNavigation/src/planner.rs`, `crates/maelstrom-core/src/costmap.rs`, `crates/maelstrom-w101/src/world_topology_pack.rs`.
- Intent: add soft runtime edge impedance / evaporating pheromone weights (mob density, recent snag counts, hazard weights) to `shortest_zone_path` and local costmaps without rebuilding static `zone.nav` or topology packs, plus Artificial Potential Field (APF) attractive/repulsive gradient shaping (`DriveSupervisor::Recover` escapes local minima).
- Evidence gate: deterministic routing tests verifying detours around penalized edges and restoration after penalty decay.
- Duplication: extends existing `blocked_edges` in `WorldTopologyPack` and `costmap.rs`; do not add a second graph engine.
- Status: implementing (APF costing & `costmap.rs` landed in `5fc64066`; multi-game spatial provider wiring tracked with `PROP-DRIVE-01`).

**PROP-TRACK-01 — Kalman + ByteTrack-style moving-target tracking**
- Layer: perception / targeting. Extends `crates/maelstrom-reflex/src/` and `MaelstromNavigation/src/steering.rs`.
- Intent: associate high- and low-confidence detections with a constant-velocity Kalman filter to predict `(x, y, vx, vy)` 1–2 frames ahead, eliminating frame-drop flicker and compensating capture-to-input latency.
- Evidence gate: offline synthetic occlusion and latency-jitter replay comparing raw-centroid chasing vs Kalman-smoothed tracking.
- Duplication: feeds existing `SteeringCommand` / `PurePursuit`; no separate targeting actuator.
- Status: implementing (`KalmanCv2D` + two-stage `ByteTrackAssociator` + `evaluate_tracking_replay` in `crates/maelstrom-reflex/src/target_tracker.rs`, `MovingTargetState` / `PurePursuit::update_moving_target` in `MaelstromNavigation/src/steering.rs` + `PurePursuitController::compute_steering_moving_target` in `MaelstromNavigation/rust/core_steering.rs`, `"target-track-step"` pipe command, MCP `evaluate_target_tracking_replay`, and closed-loop `RustJobDeckHost::run_bounded_tick` stitch landed in `0f4f8207`; live moving-target soak pending in `3D`). Real-trajectory replay 2026-12-02 in `crates/maelstrom-reflex/tests/dodge_truth_tracking.rs`. It uses game-reported Dodge mob and player paths with synthetic noisy boxes (10% missed, 10% low-confidence). Results: 8 identity switches in 2,876 assignments; median velocity error 4.7 px/s; one-row lead RMSE 2.7 px for Kalman vs 14.0 px for raw chasing, Kalman better on 58 of 58 mobs; no gain on the step-moving player. `evaluate_tracking_replay` no longer scores frames with no estimate at a (0.5, 0.5) placeholder: it scores both RMSEs over shared `paired_frames` and returns `NaN` when there is no evidence. The old placeholder hid the gain on edge-entering targets (29.4 vs 28.1 px). Live-recognizer replay 2026-12-02 (`tests/dodge_recognizer_tracking.rs`) feeds the C# `DodgeSpecialist`'s recorded threat detections from two runs to the Rust tracker, scored against game truth. Recognizer threat recall is 0.948 and player error 6.6 px. Velocity error is 9.5 px/s (Rust) vs 9.0 px/s (C#). One-action lead error is 8.8 px (Rust), 8.3 px (C#) and 22.4 px (raw). So the trackers are equally accurate, and choosing between them is about identity and coasting, not accuracy. The audit-to-frame pairing in `.local/analyze_dodge_audits.py` is one row early for mobs (an ~11 px along-motion offset).

**PROP-INVARIANT-01 — property-based invariant fuzzing, perturbation replay & Live Gremlin HIL**
- Layer: verification. Extends `crates/maelstrom-core/src/negative_contracts.rs`, `crates/maelstrom-platform/tests/negative_contract_invariants.rs`, `MaelstromNavigation`, `tools/replay_scorecard.py`, and `--replay-routine`.
- Intent: enforce the 4 language-agnostic **AutoWizard negative-contract portability invariants** (`AtomicTaskDeduplicator` TOCTOU prevention, `BoundedJitterPoller` ±10% monotonic cadence + backwards-clock rejection, `StrictTemplateValidator` fail-fast exit code `2` on missing template vars, and `VisionCircuitBreaker` OCR-timeout fallback in `negative_contracts.rs`), and combine `proptest` (Rust, dev-dependency) and `Hypothesis` (Python) offline perturbation replay (dropped frames, brightness shifts, latency spikes on golden traces), a **Headless Synthetic UI Fuzzer** (rendering mock UIs in Rust that mutate DPI `100%→150%`, aspect ratios `16:9→21:9→4:3`, red vignettes, popups, and ±3 px layout drift at 10k UI transactions/min in CI without launching a game), and a toggleable, **sandbox-only Live Gremlin** I/O middleware (injecting dropped frames, 120 ms input jitter, 25° camera bumps, and synthetic popups during *DodgeTheCreeps*/*Minecraft* runs) to prove `DriveSupervisor` and `CardWatchdog` recover on demand.
- Evidence gate: negative-contract integration suite (`negative_contract_invariants.rs`) passes; invariant properties pass across randomized seeds and perturbed golden traces; dev/test dependencies only.
- Duplication: complements `PROP-SCORE-01` (advisory scorecard) and `PROP-WATCHDOG-01` (runtime limits).
- Status: implementing (4 negative-contract guards + integration tests landed in `484c5990`; dev-dependency approval needed if adding `proptest` / `hypothesis`).

**PROP-RUST-UI-01 — strangler-fig Rust Studio IDE & Overlay (`crates/maelstrom-ide`)**
- Layer: H2M UI / host consolidation. Extends `crates/maelstrom-ide` (`eframe` + `egui` + `egui_tiles`) to replace WinForms (`MaelstromHomeForm`, `AdapterSkeletonForm`, `OverlayHudForm`).
- Intent: build a 4-zone dockable Studio IDE (Workspace tree over `games/*/`, live 60 FPS capture + `MaelstromRoiSpec` pinning viewport, sensor/telemetry/policy inspector, and `BizHawk TAStudio`-style `InputRoll` frame-indexed replay scrubber + `5W1H+BDA` log / `JobDeck` console), a VS Code-style **Command Palette (`Ctrl+Shift+P`)**, DAW/Photoshop-style **non-destructive calibration layers** (toggle ROI/lighting/MJT layers over raw traces for A/B replay), a `Blish HUD`-inspired transparent click-through Debug/Telemetry HUD overlay, and a `MaaFramework`-style priority-ordered capture/input fallback matrix per workspace. Phase 1 connects to existing `JobDeckHost` over named pipes (`interprocess`); Phase 2–3 consolidate `OperationScheduler`, `GameAdapterRegistry`, and `MaelstromDataHub` into Rust and retire WinForms.
- Evidence gate: Studio shell parity with `AdapterSkeletonForm` ROI/sensor pinning and `JobDeck` command dispatch; C#/Rust parity tests pass before retiring `ProjectMaelstrom.exe`.
- Duplication: supersedes WinForms UI iteratively without duplicating `OperationScheduler` or `GameInputLease` while Phase 1 is active.
- Status: implementing (`eframe`/`egui_tiles` 4-zone Studio shell, `GameSwitcher` & `ArbiterTelemetry` live `RustJobDeckHost` pipe sync (`83e15dd2`), `InputRoll` A/B diff (`b0d2b144`), manifest load/save, tray badge, and install/verify/uninstall UI landed in `crates/maelstrom-ide`; remaining WinForms cutover pending Gap 4).

**PROP-M2M-BUS-01 — 3-lane M2M transport split (kinetic, binary sidecar, native MCP)**
- Layer: transport / IPC. Extends `crates/maelstrom-reflex/src/frame_ring.rs`, `interprocess` named-pipe transport, and `tools/maelstrom_mcp_server.py`.
- Intent: keep M2M strictly separated into three lanes: (1) in-process wait-free/lock-free kinetic bus (`rtrb` + `ArcSwap`) for 60 Hz capture/steering/lease state; (2) versioned binary named-pipe/mmap sidecar & replay bus (`rkyv` or framed binary) for offline replay scoring, `wizwalker` (`w101_ui_tree.py`), and Python VLM/ONNX sidecars; (3) native Rust MCP server (`rmcp`) replacing the Python-to-named-pipe hop, with schema-validated **Operation Envelope v1** correlation/causation/idempotency metadata and explicit `Deprecation`/`Sunset` lifecycle fields across versioned IPC commands. Keep `tools/local_gate.py` and optional `wizwalker` workers in Python.
- Evidence gate: zero-allocation kinetic loop benchmarks; versioned schema round-trip parity tests; `rmcp` tool parity against `tools/maelstrom_mcp_server.py`.
- Duplication: replaces `tools/maelstrom_mcp_server.py` hop once native `rmcp` reaches parity; keeps `local_gate.py` and `wizwalker` isolated.
- Status: implementing (`rtrb` `0.4`, `arc-swap` `1.9`, `rkyv` `0.8`, and `rmcp` `3.12` integrated; `kinetic_bus`, `binary_bus`, and **91** native `rmcp` `MaelstromMcpServer` tools (**57** `Observe`, **33** `Propose`, **1** `Actuate`) landed; `tools/maelstrom_mcp_server.py` retired).

**PROP-SHADOW-01 — AV-style Shadow Mode calibration & disagreement bookmarking**
- Layer: calibration / replay. Extends `GameInputLease` (`Observe`), `PurePursuit`, `SubDeck` scheduler, and `MaelstromSessionRecorder`.
- Intent: run perception, `PurePursuit`, and `SubDeck` in silent dry-run while the user plays normally (`Observe` only); compare predicted vs actual user inputs each tick and auto-bookmark disagreement timestamps in the replay for zero-script workspace calibration.
- Evidence gate: offline replay fixture emits exact disagreement bookmarks when simulated human input diverges from `PurePursuit` or `SubDeck` predictions.
- Duplication: complements `PROP-DISTILL-01` (record-to-skeleton) and `PROP-COPILOT-01` (live assist) without asserting `Play` input.
- Status: implementing (`ShadowObserver` disagreement bookmarks in `e5ca68e6` + SQLite `shadow_bookmarks`, `"shadow-record"` pipe command, and Studio `InputRoll` bookmark scrubber in `b0d2b144`; live `Observe` session soak pending in `3D`).

**PROP-ACTIVE-INF-01 — Active Inference surprise-driven context acquisition**
- Layer: watchdog / recovery. Extends `PROP-WATCHDOG-01` and `PROP-PLC-01`.
- Intent: treat each Card's expected post-condition as a sensory prediction and compute POMDP-style **Value of Information (VoI)** on belief uncertainty (`PROP-BELIEF-01`); when prediction error or entropy spikes, execute one bounded, low-cost epistemic context-acquisition action (e.g., 15°–30° camera pan, tooltip hover, minimap peek, scroll) to collapse uncertainty before committing an irreversible action or waking Tier-3 VLM (`PROP-NEURAL-VLM-01`).
- Evidence gate: replay tests showing recovery after missing-tooltip/occluded-target perturbations without unnecessary VLM escalation.
- Duplication: runs as a bounded pre-escalation probe inside `PROP-WATCHDOG-01`; obeys `GameInputLease` and retry caps.
- Status: superseded. (superseded_by: PROP-WATCHDOG-01 — merged in C0 triage)

**PROP-STATEHASH-01 — sub-millisecond perceptual state-graph discovery**
- Layer: perception / UI safety. Extends `PROP-UI-TX-01` and `PROP-WATCHDOG-01`.
- Intent: compute a fast structural perceptual hash (downscaled edge-grid hash) per frame alongside input events to build a directed screen-transition graph (`Hash(A) + Action -> Hash(B)`), detecting unexpected popups, disconnects, or post-patch UI shifts in <1 ms and freezing actuation before watchdog timeouts expire.
- Evidence gate: <1 ms hash benchmark on 1080p BGRA frames plus replay test freezing actuation immediately on an injected unexpected modal popup.
- Duplication: fast pre-check feeding `PROP-UI-TX-01` and `PROP-WATCHDOG-01`; does not replace `OcrROI`/`StateROI`.
- Status: superseded. (superseded_by: PROP-SENSOR-DEFAULT-01 — merged in C0 triage)

**PROP-SIMPLEX-01 — NASA Simplex Safety Gate & FDIR recovery envelope**
- Layer: safety / preemption. Elevates `PROP-DRIVE-01`, `GameInputLease`, and `PROP-WATCHDOG-01`.
- Intent: run untrusted high-performance Complex Controllers (ONNX policy, Tier-3 VLM, experimental deck) behind a deterministic Rust **Simplex Decision Module** that checks whether proposed actions stay inside a verified recovery envelope (hazard costmap, dwell budget, protected UI keep-outs) and seamlessly hands control to the verified Safety Controller before crossing a point of no return.
- Evidence gate: synthetic replay injecting out-of-envelope VLM/policy commands proves immediate deterministic preemption without crashing or leaking `GameInputLease`.
- Duplication: wraps `PROP-DRIVE-01` and `PROP-NEURAL-*` outputs; does not create a second input owner.
- Status: superseded. (superseded_by: PROP-WATCHDOG-01 — merged in C0 triage)

**PROP-BELIEF-01 — EnKF-style Belief State & uncertainty-driven escalation**
- Layer: state estimation. Extends `crates/maelstrom-core/src/belief_state.rs`, `MaelstromDataHub`, `OcrROI`, `MeterROI`, `FlowROI`, `AudioCue`.
- Intent: maintain a lightweight live Belief State (`estimate + covariance/entropy`) fusing sparse noisy sensors with dead-reckoning pose variance plus **Soft Sensors** (virtual sensing inferring hidden states like "in combat" or "path blocked" by fusing `FlowROI`, `AudioCue`, and `MeterROI` derivatives); trigger `SLOW`, `PROP-ACTIVE-INF-01` epistemic probes, `RECOVER`, or VLM escalation when state entropy crosses a threshold rather than relying on arbitrary fixed timeouts.
- Evidence gate: offline replay comparing fixed-timeout escalation vs entropy-threshold escalation across noisy/occluded frames.
- Duplication: **MERGE CANDIDATE / runtime consumer folded_into `PROP-WATCHDOG-01`** (`belief_state.rs` core landed in `88130cfe`; entropy escalation hooks into `PROP-WATCHDOG-01`).
- Status: implementing (`crates/maelstrom-core/src/belief_state.rs` landed in `88130cfe`; runtime escalation folded into `PROP-WATCHDOG-01`).

**PROP-ACH-01 — Analysis of Competing Hypotheses (ACH) failure diagnostic matrix**
- Layer: watchdog / diagnosis. Pure-Rust module in `crates/maelstrom-core/src/ach_diagnosis.rs` under `PROP-WATCHDOG-01`.
- Intent: when `CardWatchdog` trips, score mutually exclusive failure hypotheses ($H_1$ geometry snag, $H_2$ network lag/rubber-banding, $H_3$ unexpected modal popup/focus theft, $H_4$ target despawned/already done) strictly by diagnosticity against cheap sensors (`FlowROI`, `WindowFocus`, `PROP-STATEHASH-01`, `AudioCue`) in <1 ms to pick the exact recovery card without blind retries or VLM dumps.
- Evidence gate: unit & replay tests covering each failure mode ($H_1$–$H_4$) routing to the matching recovery card deterministically.
- Duplication: runs inside `PROP-WATCHDOG-01` before `PROP-NEURAL-VLM-01` escalation; zero ML dependencies.
- Status: implementing (`ach_diagnosis.rs` landed in `9b40a024` & wired to MCP in `68d77a56`). (superseded_by: PROP-WATCHDOG-01 — merged in C0 triage)

**PROP-DAG-RAG-01 — Causal DAG-RAG procedural memory**
- Layer: planning / memory. Extends `crates/maelstrom-core/src/causal_dag.rs`, `SubDeckOperation`, `WorldTopologyPack`, `PROP-KNOWLEDGE-INGEST-01`, and `PROP-NEURAL-VLM-01`.
- Intent: unify `SubDeck`s, `zone.nav` connectors, crafting trees, and UI menus into one typed **Causal DAG** (`Precondition -> Card -> Postcondition`); solve goals via deterministic backward graph traversal first, invoking Tier-3 VLM only to bridge missing edges and welding newly post-condition-verified edges into the DAG permanently.
- Evidence gate: deterministic graph-solve tests plus offline test welding a synthesized bridge edge only after post-condition verification passes.
- Duplication: **MERGE CANDIDATE / runtime consumer folded_into `PROP-UI-TX-01` + `PROP-DISTILL-01`** (`causal_dag.rs` core landed in `88130cfe`).
- Status: implementing (`crates/maelstrom-core/src/causal_dag.rs` landed in `88130cfe`; adapter/menu binding folded into `PROP-UI-TX-01`).

**PROP-JEPA-01 — language-less JEPA latent post-condition & anomaly predictor**
- Layer: perception / research. Extends `PROP-NEURAL-PERCEPT-01` and offline `.rrd`/replay pipeline.
- Intent: train a compact offline JEPA encoder + latent dynamics predictor ($\hat{s}_{t+1} = f_\theta(s_t, a_t)$) on recorded replays to forecast expected post-action latent embeddings 500 ms ahead, providing a game-agnostic, OCR-free post-condition verifier and anomaly detector for minimal-HUD games (*The Isle*, *The Long Dark*, unfamiliar desktop apps).
- Evidence gate: offline precision/recall benchmark on held-out replay trajectories showing latent divergence detects failed/unexpected transitions before live use.
- Duplication: complements `PROP-STATEHASH-01` (fast structural hash) and `PROP-NEURAL-PERCEPT-01`; strictly research-gated on replay corpus size.
- Status: proposed (long-horizon research; model/weights require approval). (superseded_by: PROP-ORGANELLE-01 — merged in C0 triage)

**PROP-INTENT-01 — typed `GoalIntent`, `ContextSnapshot`, and MTG-style priority stack**
- Layer: scheduler / harness. Extends `OperationScheduler.cs`, `SubDeckOperation.cs`, `JobDeck.cs`, and `crates/maelstrom-core/src/card_stack.rs`.
- Intent: separate durable `GoalIntent` (target state + constraints that outlive interrupts and re-plan after recovery) from execution cards; curate a minimal `ContextSnapshot` (silent on success, rich diagnostic/keyframe slice only on watchdog trip); and formalize three execution speeds—`Sorcery` (normal cards on empty stack), `Instant` (dodge/heal/popup dismiss preempting LIFO), and `StateBasedAction` (`GameInputLease` revocation, Kill-Switch, `Escape` bypassing the stack). Enforce Poka-Yoke typestate/schema invariants so cards cannot load without `watchdog_ms` and a valid `postcondition`, and anchor spatial cards to relative `16×16` `PatchAnchor` signatures + intra-patch `Q0.16` offsets rather than raw `(x, y)` desktop pixels so invalidated underlying `Sorcery` cards fizzle cleanly after an `Instant` interrupt.
- Evidence gate: unit & replay tests verifying `GoalIntent` survives an `Instant` interrupt and re-plans, invalidated `Sorcery` cards fizzle without blind actuation, and invalid cards fail at load/compile time.
- Duplication: formalizes `SubDeckOperation` priority & `PROP-PLC-01` contracts; must not create a second scheduler.
- Status: implementing (`card_stack.rs` `ActionCardHeader`, `PatchAnchor`, `StackResolver` LIFO + fizzle + Poka-Yoke load gate, and `RustJobDeckHost` `"card-stack-step"` landed in `de089ca4`). (superseded_by: PROP-PLC-01 — merged in C0 triage)

**PROP-PHYSICS-01 — typed reference frames, proper time, `PhysicsConstants`, and utility arbitration**
- Layer: geometry / clock / arbitration. Extends `crates/maelstrom-core/src/{belief_state.rs,gameplay_pause_clock.rs}`, `MaelstromNavigation`, `GameAdapterSkeleton.cs`, and `PROP-WIN-EDGE-01`.
- Intent: enforce Rust newtype spatial reference frames (`ScreenPx`, `ClientLogicalPx`, `NormalizedRoi`, `BodyFrame`, `WorldFrame`) with explicit transforms; separate **Host Wall-Clock Time** (kill-switch/lease) from **Simulation Proper Time** (pauses during loading screens/stalls so `CardWatchdog` and PID integrals don't wind up); define per-workspace `PhysicsConstants` (p99 capture-to-input horizon, spatial quantum `px_per_deg`, terminal angular velocity); and arbitrate competing drives (Survival, Maintenance, Reward) via continuous non-linear utility curves instead of flat static priorities.
- Evidence gate: compile-time frame-mismatch rejection tests plus replay tests proving loading-screen time dilation neither trips `CardWatchdog` nor winds up PID integrals.
- Duplication: **MERGE CANDIDATE / runtime consumer folded_into `PROP-DRIVE-01` + `PROP-WIN-EDGE-01`** (`PhysicsFrames` & `gameplay_pause_clock.rs` landed in `88130cfe`).
- Status: implementing (`PhysicsFrames` & `gameplay_pause_clock.rs` landed in `88130cfe`; adapter calibration binding folded into `PROP-DRIVE-01` / `PROP-WIN-EDGE-01`).

**PROP-INPUT-HYGIENE-01 — Dual-Dispatch scan codes, pre-lease modifier hygiene & keybind import**
- Layer: actuation / workspace attach. Quarantined in `crates/maelstrom-platform` (`SafeInputActuator`) using existing `windows` crate (`SendInput`, `KEYEVENTF_SCANCODE`, `KEYEVENTF_EXTENDEDKEY`, `MapVirtualKeyExW`, `GetKeyState`, `ImmGetContext`).
- Intent: emit hardware scan codes for `Locomotion`/`RawGame` slots and virtual keys/Unicode for `Desktop`/`TextEntry` slots; snapshot and neutralize stuck modifiers (`CapsLock`, `NumLock`, `Alt`, `Shift`, active IME) before acquiring `GameInputLease` and restore on release; add read-only workspace keybind importers (Minecraft `options.txt`, Skyrim `ControlMap_Custom.txt`, W101 user settings) feeding `skeleton_slots`.
- Evidence gate: unit tests verifying dual-dispatch scancode/extended-key flags, modifier snapshot/restore symmetry, and offline keybind parser fixtures.
- Duplication: extends `PROP-ACTUATION-01` and `PROP-EMULATION-01`; zero new production crates.
- Status: proposed (bundle early). (superseded_by: PROP-ACTUATION-01 — merged in C0 triage)

**PROP-LIFECYCLE-01 — out-of-game process, launcher handoff & HWND resilience**
- Layer: host / process supervision. Extends `JobObjectGuard`, `GameInputLease`, and `crates/maelstrom-platform/src/session_lifecycle.rs` using Win32 `SetWinEventHook`, `CreateToolhelp32Snapshot`, `QueryFullProcessImageNameW`, and `IsHungAppWindow`.
- Intent: replace raw process-name matching with `SessionAnchor { pid, hwnd, exe_hash, profile_tag }` to disambiguate multi-instance clients; follow launcher → child PID handoffs; rebind WGC capture cleanly across fullscreen/borderless HWND recreations; detect `WerFault.exe` crashes and hung windows to emit typed `ClientFault` events instead of generic `CardWatchdog` timeouts.
- Evidence gate: offline mock-HWND lifecycle tests proving clean rebind on HWND swap and typed `ClientFault` on simulated hang/crash.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-ATTACH-01` + `PROP-WIN-EDGE-01`** (`SessionAnchor` landed in `session_lifecycle.rs` via `a492ffa8`).
- Status: implementing (`session_lifecycle.rs` landed in `a492ffa8`; remaining HWND rebind folded into `PROP-WIN-EDGE-01`).

**PROP-SAFETY-REV-01 — Reversibility tiers & automatic save-state snapshots**
- Layer: safety / card schema. Extends `JobCardSpec`, `skeleton_slots`, and `PROP-PLC-01`.
- Intent: add mandatory `reversibility: Reversible | Costly | Irreversible` to every card/slot, hard-blocking `Irreversible` actions unless an explicit human confirmation token is present in `CoPilot`/`Play`; add a `SaveSnapshotGuard` for single-player training workspaces (*Minecraft*, *Skyrim*, *FNV*, *Tropico*) using directory-hash change detection (`blake3`/`sha2`) and optional `zstd` snapshots before running any unverified `Candidate` deck.
- Evidence gate: schema/load test rejecting unconfirmed `Irreversible` execution; temp-dir test verifying snapshot skip on unchanged hash and rollback on mutated save.
- Duplication: complements `PROP-PLC-01` Poka-Yoke checks and UI keep-outs; `blake3`/`zstd` optional with approval.
- Status: proposed (bundle early). (superseded_by: PROP-PLC-01 — merged in C0 triage)

**PROP-SENSOR-INVARIANT-01 — illumination-invariant ROIs & multi-condition calibration fixtures**
- Layer: perception / sensors. Pairs with `PROP-SENSOR-DEFAULT-01` (`GameAdapterSkeleton`, `MeterROI`, `template_match`, `tools/replay_scorecard.py`).
- Intent: evaluate `MeterROI` via CIE Lab / HSV chroma ratios (`palette`, SIMD/`bytemuck`) and normalized edge templates (`imageproc`) rather than brittle raw RGB thresholds so day/night cycles, rain/fog, low-HP red vignettes, and UI mods do not break reads; add multi-condition fixture slots (`normal`, `night_fog`, `low_hp_vignette`, `modded_ui`) to `replay_scorecard.py`.
- Evidence gate: synthetic brightness/tint/vignette perturbation fixture tests pass across all 4 condition classes.
- Duplication: directly upgrades `PROP-SENSOR-DEFAULT-01`; `palette` + `imageproc` require approval before adding to `Cargo.toml`.
- Status: proposed (pair with `PROP-SENSOR-DEFAULT-01`). (superseded_by: PROP-SENSOR-DEFAULT-01 — merged in C0 triage)

**PROP-QOS-GOV-01 — hardware contention & GPU/VRAM QoS governor**
- Layer: platform / resource governance. Extends `crates/maelstrom-platform/src/session_lifecycle.rs` using Win32 `IDXGIAdapter3::QueryVideoMemoryInfo` + PDH GPU engine counters + `BELOW_NORMAL_PRIORITY_CLASS` (vendor-agnostic baseline), with optional `nvml-wrapper`, `sysinfo`, and `core_affinity`.
- Intent: poll GPU utilization and VRAM headroom every 500 ms; pin background replay encoding/indexing to efficiency cores at `BELOW_NORMAL` priority; automatically throttle non-essential perception ticks and offload Tier-3 VLM / offline distillation to a LAN worker when local GPU load exceeds 80–85% or VRAM headroom drops below ceiling.
- Evidence gate: mocked GPU-pressure unit tests verifying shedding/offload hysteresis without starving the 60 Hz kinetic loop.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-SOAK-01`** (`ResourceGovernor` landed in `session_lifecycle.rs` via `a492ffa8`).
- Status: implementing (`ResourceGovernor` landed in `a492ffa8`; live GPU counter soak folded into `PROP-SOAK-01`).

**PROP-REPLAY-IDX-01 — 3-tier storage distillation funnel (`MCAP` + `LeRobot v3` + SQLite WAL)**
- Layer: telemetry / storage. Extends `MaelstromSessionRecorder`, `PROP-SHADOW-01`, `PROP-RUST-UI-01`, and `tools/replay_scorecard.py`.
- Intent: eliminate 60 FPS disk bloat via a 3-tier funnel: (1) Hot RAM ring buffer (30–60 s, zero disk I/O); (2) event-triggered flush (watchdog trips, Shadow Mode overrides, AARs) into crash-safe `MCAP` (`zstd` 1 MiB chunks + footer index) + hardware `NVENC`/MFT video (`windows-capture`, zero FFmpeg); (3) Adaptive VFR (60 FPS only during kinetic/combat, 2–5 FPS or pHash-delta in menus/idle, ROI-only soak mode). Tag every episode with a Provenance Header (`pack_version`, `game_build`, `lighting_regime`, `p99_latency_ms`, `outcome`), enrich offline into `store/index.sqlite` (SQLite WAL via `rusqlite`, optional offline DuckDB) and curated `LeRobot v3.0` (Parquet + MP4 shards), trim fixed bugs to 3-second pinned golden regression slices, and LRU-prune unbookmarked clips under a hard per-workspace quota (e.g., 5 GB).
- Evidence gate: quota-pruner and SQLite WAL query tests across synthetic multi-session event indexes.
- Duplication: replaces raw disk-bloat capture while feeding `PROP-SCORE-01` and `PROP-RUST-UI-01`; `rusqlite` `0.43` WAL `ReplayIndexStore` is integrated (`592d7fe2`), while `MCAP`/`LeRobot v3` and any video-capture crate remain gated.
- Status: implementing (`rusqlite` WAL `ReplayIndexStore` + `ReproBundle` LRU pruner landed; `MCAP`/`LeRobot v3` capture funnel deferred until Studio soak phase).

**PROP-UX-ONBOARD-01 — "5-Minute First-Win" guided onboarding contract**
- Layer: H2M UX / workspace setup. Extends `crates/maelstrom-ide/src/studio_shell.rs` (`PROP-RUST-UI-01`), `GameAdapterSkeleton`, `PROP-SHADOW-01`, `PROP-DISTILL-01`, and `PROP-INPUT-HYGIENE-01`.
- Intent: ship 4 starter Genre Presets (`3D-Action`, `Macro-UI`, `Desktop`, `Turn-Based`) pre-populating capture/input fallback matrices, `PhysicsConstants`, and `DriveSupervisor` bounds, plus a 4-step Studio wizard (*Attach Window → Auto-detect DPI/HDR/Keybinds → Pick Preset → 2-min Shadow Mode → 1-click dry-run & Verify*). Follow the 3-stage lazy-grounding & discovery lifecycle (*Minecraft* reference runbook): Stage 0 Cold Start → Stage 1 Shadow Mode grounding (UIA/OCR + 1-shot VLM hint + `Provisional` monotonic bar-fill check + `Sequitur` skill mining) + sandbox $L^*$ probing → Stage 2 Crystallization into `hud-calib.json`, with strict `Draft → Candidate → Verified` card promotion and Verified-only Deck composition.
- Evidence gate: end-to-end offline smoke test onboarding a blank workspace fixture to its first `Verified` micro-card via wizard commands.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-ONBOARD-ATTACH-01`** as its Studio wizard UI view (`OnboardingWizardState` renderer already landed in `studio_shell.rs` via `bdf26f62`).
- Status: implementing (`OnboardingWizardState` renderer landed in `bdf26f62`; backend command chain consolidated in `PROP-ONBOARD-ATTACH-01`).

**PROP-PLUGIN-WASM-01 — sandboxed `.wit` / `Extism` hot-loadable game adapters**
- Layer: plugin runtime. Extends `GameAdapterSkeleton` / `GameAdapterRegistry` (`games/<id>/adapter.wasm`).
- Intent: keep 80% of each workspace declarative (`manifest.json`, `hud-calib.json`, `decks.json`) and compile the remaining 20% bespoke game logic (custom HUD math, minigame state machines) into a sandboxed `.wasm` plugin implementing a canonical `.wit` / `Extism` contract (`wasmtime` + `wit-bindgen`)—giving hot-reload and hard memory/Win32/FS isolation so generated or custom adapters can never crash `GameInputLease`.
- Evidence gate: host loads a sample `.wasm` adapter fixture, enforces capability isolation (no FS/Win32 access), and hot-reloads without restarting the scheduler.
- Duplication: extends `GameAdapterSkeleton`; `wasmtime` `51` (`WasmAdapterHost`) is integrated (`fd3d1ff2`); `extism` is not adopted.
- Status: implementing (`wasmtime` `51` `WasmAdapterHost` + digest-checked `HotReloadWasmSlot` fail-closed swap landed in `crates/maelstrom-platform/src/wasm_adapter.rs`; full `.wit` component ABI remains parked Tier 4).

**PROP-FOUNDRY-01 — offline Adapter Foundry (`ingest -> generate -> quench -> promote`)**
- Layer: offline tooling / codegen. Complements `PROP-PLUGIN-WASM-01`, `PROP-DISTILL-01`, and `PROP-INVARIANT-01`.
- Intent: build an offline CLI foundry that ingests read-only game configs (`options.txt`, `ControlMap_Custom.txt`), Shadow Mode frames, and the canonical `.wit`/JSON skeleton, generates declarative JSON first and `.wasm` Rust logic only when needed, and quenches every artifact through 3 automated gates (`cargo component build`, `proptest` invariants, `replay_scorecard.py`) before explicit human `Promote Verified`.
- Evidence gate: offline batch run generates and verifies a starter workspace fixture end-to-end without touching core runtime code or auto-promoting live.
- Duplication: extends `PROP-DISTILL-01` into compiled `.wasm` plugins; strictly offline. (Long-horizon capstone: compile distilled cross-game mechanics into standalone Bevy ECS prototypes with `bevy_remote` BRP so Maelstrom can playtest and patch its own generated vertical slices.)
- Status: superseded. (superseded_by: PROP-DISTILL-01 — merged in C0 triage)

**PROP-CV-PATCH-01 — Eurorack `CV`/`Gate` signal primitives & Tsetlin Boolean rule distillation**
- Layer: perception / signal DSP / glass-box ML. Extends `PROP-HYSTERESIS-01`, `PROP-PLC-01`, and `PROP-SHADOW-01`.
- Intent: model `MeterROI`, `FlowROI`, and `AudioCue` as normalized `[0.0, 1.0]` `CV` streams routed through pure-Rust DSP primitives (`SlewLimiter`, `Differentiator`, `Comparator`, `SampleAndHold`) emitting binary `Gate` triggers; optionally train a CPU-only **Tsetlin Machine** (unapproved concept — note: no published `tsetlin-rs` crate was verified on crates.io; clean-room only if ever scheduled) offline on Shadow Mode bitsets to distill human-readable `AND`/`NOT` Boolean clauses directly into `decks.json` Contacts. (Research notes: Negative Selection detectors under `PROP-STATEHASH-01`; HDC bit-vectors and Echo State Networks as lightweight future options under `PROP-TRACK-01`.)
- Evidence gate: pure-Rust DSP primitive unit tests plus offline Tsetlin rule-extraction fixture verifying human-readable clause output matches `PROP-PLC-01`.
- Duplication: unifies `PROP-HYSTERESIS-01` and allostasis math into reusable signal blocks.
- Status: implementing (`signal_cv.rs` DSP primitives landed in `0ad07d48`; Tsetlin distillation unscheduled/unverified crate). (superseded_by: PROP-HYSTERESIS-01 — merged in C0 triage)

**PROP-PACKML-01 — 7-state PackML machine lifecycle for `OperationScheduler`**
- Layer: scheduler / state model. Extends `OperationScheduler.cs`, `MaelstromHostLifecycle.cs`, and `crates/maelstrom-core`.
- Intent: standardize scheduler lifecycle on a compact 7-state PackML (`ISA-TR88.00.02`) subset: `Idle`, `Starting`, `Execute`, `Suspending` (external wait: loading screen, lag, focus loss, HWND swap), `Holding` (internal fault: watchdog trip, snag, missed click), `Aborting` (kill-switch / `Escape`), and `Clearing` (safe reset)—cleanly separating external starvation from internal faults in telemetry, Studio UI, and VLM context.
- Evidence gate: deterministic state-transition table tests covering all valid/invalid edges and proving `Suspending` vs `Holding` classification.
- Duplication: formalizes existing scheduler lifecycle states without adding a second scheduler.
- Status: superseded. (superseded_by: PROP-PLC-01 — merged in C0 triage)

**PROP-CONTROL-PATTERN-01 — UIA / OPC-UA unified Control Patterns & ISA-88 Recipe separation**
- Layer: adapter / UI contract. Extends `GameAdapterSkeleton.cs`, `MaelstromRoiSpec`, `PROP-UIA-DESKTOP-01`, and `PROP-UI-TX-01`.
- Intent: attach semantic contracts (`AutomationML`/`AAS`: meaning, valid range, update rate, dependent cards) to every `MaelstromRoiSpec`, unify desktop UIA and game pixel/audio surfaces behind 6 abstract **Control Patterns** (`Invoke`, `Toggle`, `Value`, `RangeValue`, `Selection`, `Scroll`) plus `ISA-88` Recipe-vs-Equipment separation, and standardize a ~25-verb **Universal Player Vocabulary** (`Interact`, `ConfirmModal`, `CancelModal`, `Loot`, `HealSelf`, `Dodge`, `OpenInventory`, `MoveTo`, `LookAt`, `ToggleMap`, etc.) so identical `SubDeck` procedures transfer directly across Win32 UIA apps, *Skyrim*, *FNV*, *Minecraft*, and *W101* by swapping `skeleton_slots`.
- Evidence gate: identical `SubDeck` recipe executes cleanly against both a Win32 UIA mock and a visual ROI mock via the same Control Pattern trait.
- Duplication: unifies `PROP-UIA-DESKTOP-01` and `PROP-UI-TX-01` under one interface.
- Status: superseded. (superseded_by: PROP-ADAPTER-01 — merged in C0 triage)

**PROP-DURABLE-SCHED-01 — Calendar `RRULE`/misfire scheduling, EDF arbitration & Durable Execution**
- Layer: multi-hour scheduling / crash recovery. Extends `OperationScheduler.cs`, `W101AccountScheduleRunner.cs`, `crates/maelstrom-core/src/durable_scheduler.rs`, and `crates/maelstrom-platform/src/operation_scheduler.rs`.
- Intent: add calendar-grade recurrence (`RRULE`) + quiet windows (UTC resets, server maintenance, overnight distillation), per-workspace **Session-Pacing Envelopes** (explicit max continuous runtime + mandatory cool-down/idle bounds so forgotten loops never run unattended indefinitely), Quartz-style **Misfire Policies** (`Skip | FireNow | Coalesce`), **Earliest Deadline First (EDF)** task arbitration, **Top-Half / Bottom-Half ISR split** (microsecond reflex flags vs deferred ACH/VLM work), and **Temporal-style Durable Execution** (separating deterministic `SubDeck` Workflows replayed from local event history to resume mid-route after a crash from side-effecting OS/OCR/VLM Activities).
- Evidence gate: offline crash-mid-route replay test proving durable resume from last committed milestone, plus misfire policy (`Skip`/`FireNow`/`Coalesce`) and EDF unit tests.
- Duplication: extends `OperationScheduler` and `W101AccountScheduleRunner`; never uses Windows Task Scheduler (`schtasks`).
- Status: released (`durable_scheduler.rs` in `a492ffa8`, `DurableOperationScheduler` in `2bebef21`, runtime `SessionPacingEnvelope` cooldown gate + `MisfirePolicy` + `EDF` + durable `workflow_milestones.json` + `scheduler-pacing-eval` in `bb6ececf`, and zero-dep RFC-5545 subset `RruleSpec` evaluator landed).

**PROP-CLASSIC-ML-01 — pure-software "AI-without-AI" statistical & combinatorial engines**
- Layer: offline learning / planning / adaptation. Extends `crates/maelstrom-core/src/classic_ml.rs`, feeding `PROP-WATCHDOG-01`, `PROP-DISTILL-01`, `PROP-UI-TX-01`, `PROP-DAG-RAG-01`, and `PROP-PLC-01`.
- Intent: build inspectable, zero-GPU, deterministic learning and planning primitives that emit auditable data or Rust rules instead of opaque weights:
  1. **Contextual Bandits** (`LinUCB` / Thompson Sampling, candidate crate `trashpanda`): `Yes / No / Maybe` recovery-card selection under `CardWatchdog` with microsecond posterior updates.
  2. **Black-Box Evolution & Quality-Diversity** (`CMA-ES` + `MAP-Elites`, candidate crate `fcmaes-core`): 10,000-trial offline parameter sweeps over PID gains, MJT durations, and ROI thresholds producing a specialist grid (fastest, smoothest, most lag-tolerant).
  3. **Active Automata Learning ($L^*$ Mealy machines)**: offline sandbox UI probing to infer minimal, exact Finite State Machines for `decks.json`.
  4. **Grammar Induction (`Sequitur` / `BPE`)**: lossless compression over Shadow Mode `InputRoll` traces to mine hierarchical `SubDeck` macros automatically.
  5. **Hoeffding Streaming Decision Trees**: single-pass statistically bounded splits exporting auditable `if/else` thresholds straight into `decks.json`.
  6. **Seeded MCTS (UCT)**: millisecond deterministic rollouts over the Causal DAG (`PROP-DAG-RAG-01`) for turn-based combat (*Wizard101*) and macro build orders (*Tropico*).
- Evidence gate: deterministic seeded unit/offline-replay tests for each engine; candidate crates (`trashpanda`, `fcmaes-core`) require a recorded passing 4-vector verdict in Section `F.1` before adding to `Cargo.toml`.
- Duplication: complements `PROP-CV-PATCH-01` (Tsetlin clauses) and minimizes Tier-3 VLM (`PROP-NEURAL-VLM-01`) invocations.
- Status: implementing (`RecoveryBandit` + `Sequitur` skill miner in `d2a653ca`, verified patch-anchored Behavioral Cratification `cratify_verified_card_sequences` + zero-dep `TernaryEchoStateReservoir` (`ESN`) in `classic_ml.rs`, and `2.5 KiB` `10,240`-trit Balanced-Ternary HDC `TernaryHv10k` + `4×4` `OnlineTernarySom` topological Deck clusterer + `4 KiB` `CountMinSketch4x256` in `ternary_hdc.rs` landed in `de089ca4`; external `CMA-ES`/$L^*$/Hoeffding sweeps remain parked Tier 4).

**PROP-ORGANELLE-01 — 5-Tier "Compiled Intelligence" ladder & pure-Rust `Burn` micro-organelles**
- Layer: ML architecture / offline gym. Extends `crates/maelstrom-core/src/intelligence_ladder.rs` & `crates/maelstrom-reflex/src/onnx_detector.rs`; unifies `PROP-NEURAL-PERCEPT-01`, `PROP-NEURAL-POLICY-01`, `PROP-NEURAL-VLM-01`, and `PROP-FOUNDRY-01`.
- Intent: allocate intelligence strictly by economic tier so discoveries compile *downward* over time (Tier 4 → Tier 2/3 → Tier 0/1):
  - **Tier 0 (`<0.1 ms`):** Deterministic & Formal (PID, PackML, Simplex, pure-Rust `OxiZ` SMT solver verifying `decks.json` keep-out invariants).
  - **Tier 1 (`0.5–5 ms`):** Symbolic & Search (`polyanya`, Causal DAG, seeded MCTS, $L^*$ automata).
  - **Tier 2 (`0.1–2 ms`):** Statistical & Evolutionary (Bandits, EnKF, `CMA-ES`, Tsetlin, SPC).
  - **Tier 3 (`2–15 ms`):** Compact Neural Organelles (1–10 MB `Burn`/`ort` Policy-Value + MCTS for *Wizard101* combat/boss cheats, Apache-2.0 NMS-free `RF-DETR` over AGPL `YOLO26`, GNN edge scorers, Tabular `TabPFN`/GBDT, JEPA latent checks; offline `SAM 3` auto-labeling).
  - **Tier 4 (`1–3 s`):** Local Multimodal Operator SLM (3B–9B, e.g. `Qwen3.5-9B` / `Gemma 4 E4B` fine-tuned on `rmcp` tool schemas + `OS-Atlas`/`AgentNet`) strictly for cold-start onboarding, unseen modal recovery, and offline Foundry `.wasm` generation.
  - **3-Wave Rollout:** Wave 1 locks Tiers 0/1/3-OCR; Wave 2 adds CPU-only Tier 2 adaptation; Wave 3 wires the Ubuntu/RTX Offline Gym (`Burn` nightly training on `LeRobot v3` Parquet shards) + Tier 4 escalation. Pair with Studio Workload Presets (`60 Hz Kinetic Loop`, `Wizard101 Combat`, `Unseen Game Onboarding`) in `PROP-RUST-UI-01`.
  - **Sovereign Compound AI & AI-as-Utility Boundary (`Aaroneous FB-001..FB-003` fold):** Deterministic Rust substrate (`rustc`, `check_glassbox.py`, `#[repr(C)]` layouts, conservation/kinematic bounds, and Ring-0/1 sensor/lease buses) is the sole source of truth (`0.0%` idle CPU / `0` active ring allocations when idle). Untrusted models run strictly as stateless utilities (`AiUtilityRole`: `Synthesize | Diagnose | Compare | HumanEdge`), gated **never on model confidence scores** (`adjudicate_ai_utility_output` ignores raw confidence and checks schema/checksum/conservation/cycle-breaker), with immutable base weights + KV-pinned `PrefixCacheGuard` + suffix state injection and a 32-slot zero-heap `DiagnosticCycleBreaker` (`hash(diagnostic_code, target_span)`).
- Evidence gate: offline W101 combat simulator MCTS+Policy-Value win-rate benchmark; `adjudicate_ai_utility_output` rejects `0.999` confidence with invalid schema; `DiagnosticCycleBreaker` halts repeated failed fixes; license audit excluding AGPL weights from runtime bundles.
- Duplication: organizes existing `PROP-NEURAL-*` entries and folds `Aaroneous FB-001..FB-003` AI-as-Utility invariants into one 5-tier economic ladder; `burn`/`candle-core`/`oxiz`/`rf-detr` remain parked until their 4-vector dependency verdict passes.
- Status: implementing (5-tier `intelligence_ladder.rs` in `b0e39f26` + `AiUtilityRole`, confidence-agnostic `adjudicate_ai_utility_output`, `PrefixCacheGuard`, `DiagnosticCycleBreaker`, and `ai-utility-adjudicate` landed in `8e2f4042`; external neural crates & weights parked Tier 4).

**PROP-MEM-AUTO-01 — opt-in read-only engine reflection & cross-modal differential telemetry**
- Layer: perception / optional telemetry oracle. Quarantined in `crates/maelstrom-platform/src/{telemetry_oracle.rs,client_memory.rs}` (`allow_memory_telemetry = false` by default).
- Intent: for explicitly authorized, zero-anti-cheat single-player/local-sandbox workspaces only (strictly `PROCESS_VM_READ | PROCESS_QUERY_INFORMATION`, zero writes, zero injection, zero file modification), add a 4-tier read-only telemetry ladder that binds `Unbound` semantic slots automatically and falls back gracefully to Vision (`OcrROI`/`MeterROI`) whenever disabled or after a patch: (1) passive pipes (`MumbleLink`, local BDS oracle, logs); (2) Unity IL2CPP/Mono & Unreal `GNames`/`GObjects` reflection mapping; (3) Shadow-Mode cross-modal differential scanning (`OcrROI`/`MeterROI` deltas correlated against `i32`/`f32` addresses + SIMD AOB signature); (4) read-only community AOB tables.
- Evidence gate: strictly rejects any write handle or anti-cheat-flagged target; requires 2+ fresh-launch stability verification before promoting a discovered AOB binding from `Candidate` to `Verified`, and proves seamless fallback to Vision on signature miss.
- Duplication: complements `PROP-ORACLE-01` and `PROP-ADAPTER-01` without coupling core decks to memory offsets.
- Status: implementing (opt-in `telemetry_oracle.rs` policy in `b0e39f26` & `Win32ReadOnlyMemoryReader` in `client_memory.rs`; engine reflection parked Tier 4, strictly opt-in).

**PROP-VIO-SYNTH-01 — Synthetic-IMU VIO, optical-flow corridor balancing & EKF source switching**
- Layer: navigation / localization. Extends `PROP-DRIVE-01`, `PROP-BELIEF-01`, `FlowROI`, and `GameInputLease`.
- Intent: treat `GameInputLease` commands (`dx, dy` mouse deltas + `WASD` holds) as a **Synthetic IMU** fused with `FlowROI` feature tracking in an EKF for zero-memory 3D dead-reckoning; add insect-inspired **left/right flow balancing** (hallway centering without a navmesh) and **flow divergence** (time-to-contact obstacle braking); implement ArduPilot/PX4-style **EKF source switching** (seamless handover from absolute "GPS" pipes like `MumbleLink`/`bds-oracle`/`PROP-MEM-AUTO-01` to VIO/flow whenever telemetry drops). Keeps core I/O cleanly abstracted so a future `maelstrom-io-mavlink` crate can target physical rovers/drones.
- Evidence gate: offline synthetic corridor & occlusion replay verifying automatic centering, time-to-contact braking, and clean GPS→VIO handover without steering discontinuities.
- Duplication: feeds existing `PoseEstimate` and `DriveSupervisor`; zero new production crates required.
- Status: superseded. (superseded_by: PROP-DRIVE-01 — merged in C0 triage)

**PROP-GATE-SFW-01 — 3-Layer SFW Gate, `LocalOnly` egress lock & unified `F12` Boss-Key**
- Layer: privacy / content safety. Extends `crates/maelstrom-core/src/privacy_gate.rs`, `settings.toml`, `PROP-ADAPTER-01` (`[privacy]`), `PROP-SEC-01`, and `GameInputLease`.
- Intent: boot into `sfw_strict` by default (hiding `content_rating = "nsfw"` workspaces and disabling mature sinks unless explicitly unlocked); enforce workspace-level `egress_policy = "LocalOnly"` (hard-blocking cloud APIs/webhooks so Tier-4 escalations stay on localhost/LAN) and `ephemeral_ram = true` (RAM-only ring buffer, no raw video frames flushed to disk); wire the global `F12` Boss-Key to atomically release `GameInputLease`, stop haptic devices, clear overlay framebuffers, unmount `vault.db`, and revert Studio to `sfw_strict`.
- Evidence gate: egress test proving `LocalOnly` blocks all non-loopback/LAN hosts; Boss-Key integration test verifying atomic teardown and zero disk writes in `ephemeral_ram` mode.
- Duplication: extends `PROP-SEC-01` and `PROP-SOAK-01`; keeps `maelstrom-core` 100% SFW; absorbs opt-in `PROP-VAULT-ENC-01` and `PROP-SINK-MATURE-01` feature flags under Tier 4.
- Status: implementing (3-layer SFW gate + `LocalOnly` egress + `ReadOnlyBusSink` in `031407da`, plus unified `boss-key-f12` atomic teardown & `egress-policy-check` wired across `RustJobDeckHost` and Studio `trigger_panic_stop_f12` in `bb6ececf`; opt-in encrypted vault/mature sinks remain parked Tier 4).

**PROP-VAULT-ENC-01 — encrypted metadata vault for mature workspaces (`maelstrom-vault`)**
- Layer: storage / privacy. Extends `PROP-REPLAY-IDX-01` (`rusqlite` with `bundled-sqlcipher-vendored-openssl`).
- Intent: keep SFW workspaces on plain `store/index.sqlite` while isolating NSFW workspace metadata and bookmarked clips into an AES-256 encrypted `vault.db` mounted in memory only while `mature_local` is unlocked, sharing the exact same schema as `PROP-REPLAY-IDX-01`.
- Evidence gate: encrypted DB unreadable without unlock key; schema parity tests against `index.sqlite`.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-GATE-SFW-01`** as an opt-in Tier 4 feature; requires crate approval.
- Status: parked under `PROP-GATE-SFW-01` (opt-in Tier 4 feature).

**PROP-SINK-MATURE-01 — opt-in mature bus consumers (`feature = "mature-sinks"`)**
- Layer: optional read-only bus sinks. Isolated crates outside default SFW builds; zero access to `GameInputLease`.
- Intent: keep `maelstrom-core` 100% SFW while supporting isolated read-only `ContextSnapshot`/`AudioCue`/`FlowROI` subscribers behind `feature = "mature-sinks"`: `maelstrom-sink-haptics` (`buttplug` WebSocket / `TCode v0.4` splines + optical-flow-to-motion + optional BLE HR/HRV biofeedback PID), `maelstrom-sink-translator` (`LocalOnly` abliterated SLM VN/RPG translation overlay for Ren'Py/RPG Maker/Unity), `maelstrom-sink-loupe` (512×512 LAN `StreamDiffusion` overlay), and `maelstrom-sink-companion` (VRM/Live2D + optional local full-duplex voice/vision).
- Evidence gate: default SFW build verifies zero mature crates compiled; read-only bus trait enforces compile-time isolation from `GameInputLease`.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-GATE-SFW-01`** as opt-in Tier 4 consumers on `PROP-M2M-BUS-01`.
- Status: parked under `PROP-GATE-SFW-01` (feature-gated Tier 4; external crates require approval).

**PROP-PORTAL-WS-01 — browser portal container workspaces**
- Layer: workspace inheritance. Extends `PROP-ADAPTER-01` (`archetype = "browser-portal"`).
- Intent: allow a parent browser-portal workspace to isolate `<canvas>`/iframe chrome, age-gates, and ad dismissal once and auto-spawn ephemeral child profiles per mini-game URL slug (`minigames/<url-slug>/`) using `PerceptualHash`, `FlowROI`, and `PaddleOCR` under `ephemeral_ram = true`.
- Evidence gate: offline DOM/iframe isolation fixture test spawning isolated child state per URL slug.
- Duplication: extends `PROP-ADAPTER-01` workspace discovery.
- Status: superseded. (superseded_by: PROP-ADAPTER-01 — merged in C0 triage)

**PROP-AUTOFILL-01 — demo-to-skeleton candidate autofill**
- Layer: onboarding / learning. Extends `MaelstromSessionRecorder.cs`, `mimicry.rs` (`GenericDemonstrationTrace`, `BindingDiscoveryEngine`, `GenericAutoCardSynthesizer`), `GameAdapterSkeleton.PinRoi/PinSensor/PinAction/PinDeck`.
- Intent: turn a recorded human session into proposed `Candidate` skeleton entries with provenance: discovered key/mouse triggers, ROI crops that changed at each action, repeated state transitions, and starter decks. Writes only `Candidate` JSON; never promotes to `Verified`.
- Evidence gate: offline replay of the generated pack reproduces the recorded post-conditions before a human accepts it; unknown or ambiguous segments stay unpopulated with a reason.
- Duplication: **MERGE CANDIDATE / superseded_by `PROP-AUTOFILL-RUST-01`** (implementation slice of `PROP-DISTILL-01`).
- Status: Python reference oracle landed in `29096ddc`. (superseded_by: PROP-AUTOFILL-RUST-01)

**PROP-KNOWLEDGE-BIND-01 — compiled knowledge index to runtime facts/capabilities**
- Layer: knowledge / runtime. Extends `tools/game_knowledge_db.py`, `game_knowledge_index.py`, `game_knowledge_query.py`, `AdapterFactDefinition`, `MaelstromCapabilityRouter`, `PROP-FNREQ-01`.
- Intent: compile slow research (entity types, relationships such as `effective_against`/`required_tool`, localization aliases) into an immutable per-revision lookup and expose it as typed facts plus function-request allowlists. Runtime becomes O(1) dictionary/binary lookup, not per-tick JSON or inference.
- Evidence gate: two games with different entity vocabularies answer the same lookup contract at a pinned revision; unknown entity/tool fails closed; index hash is recorded in the decision record.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-AUTOFILL-RUST-01` + `PROP-FACTS-01`** (`knowledge_index.rs` & `knowledge_db.rs` landed; DB→index builder & entity binding live in `PROP-AUTOFILL-RUST-01`).
- Status: implementing (`knowledge_index.rs`, `knowledge_db.rs` landed). (superseded_by: PROP-AUTOFILL-RUST-01)

**PROP-AUTOFILL-RUST-01 — canonical Rust autofill and knowledge binding**
- Layer: core / platform. Extends `crates/maelstrom-core/src/{mimicry.rs,knowledge_index.rs,adapter_manifest.rs,routine_graph.rs,virtual_patch.rs,lib.rs}` and `crates/maelstrom-platform/src/{knowledge_db.rs,deck_pipe_server.rs,mcp_host.rs,runner_main.rs}`.
- Intent: implement the `PROP-AUTOFILL-01` and offline half of `PROP-KNOWLEDGE-BIND-01` behavior in a pure `skeleton_autofill` module. Consume `GenericDemonstrationTrace` with a side-channel meta object for intents, entities, sensor specs and deck IDs; emit `FunctionBinding`/`SkeletonSlotState` candidates, `SensorBinding`s and `RoutineGraph`s; stage all proposed file mutations in memory as a SHA-256 digest-bound **`CandidatePatchSet` / `VirtualPatchSet`** (`virtual_patch.rs`, materialized only through explicit per-hunk `ReviewSelection` approval after checking `base_digest` and path traversal); bind observed entities through `KnowledgeRevisionIndex`.
- Evidence gate: parity fixtures against `tools/skeleton_autofill.py`; `virtual_patch.rs` FIPS 180-4 SHA-256 & selective hunk approval unit tests pass; scoped `cargo test`; no new production dependency; Candidate-only output with no manifest mutation or promotion.
- Duplication: supersedes the Python tool as canonical; reuses `BindingDiscoveryEngine`, `normalize_input_token`, `KnowledgeRevisionIndex` and `RoutineGraph` rather than forking them.
- Status: implementing (`skeleton_autofill.rs`, `knowledge_db::build_knowledge_revision_index`, `virtual_patch.rs`, and CLI/pipe/MCP `autofill-skeleton` landed in `63c7056d`/`f3fe1cf4`). Parity evidence met 2026-12-02: `crates/maelstrom-core/tests/autofill_python_parity.rs` replays 100 seeded traces (generator `tools/make_autofill_parity_corpus.py`; also run on 300) and Rust matches the Python output on every field of every accepted trace and rejects the same 11 traces. Two differences are deliberate Rust improvements: key tokens are canonicalized (`q` -> `Q`, `Shift` -> `LSHIFT`, matching manifest tokens) and deck IDs hash with SHA-256 instead of SHA-1. The Python tool, its test and the corpus generator were removed the same day on the owner's go-ahead; the checked-in corpus is the frozen oracle.)

**PROP-UI-STATE-01 — normalized UI format, screen-state vocabulary & `TickRubricFrame`**
- Layer: perception / state model. Extends `crates/maelstrom-core/src/{rubric_frame.rs,state_hash.rs}`, `GameAdapterSkeleton.provides_data`, `PROP-SENSOR-DEFAULT-01`, `PROP-UI-TX-01`, `ContextAnchorRegistry`.
- Intent: define a game-neutral screen-state schema: modal stack, widget taxonomy (label, button, slot, bar, list, prompt), text normalization/localization aliases, layered overlays, focus owner, and an explicit `unknown` state, paired with a fixed-shape, zero-alloc `TickRubricFrame` (`edge_phash`, 256-bit `rubric_bits: [u64; 4]` spatial grid for O(1) `XOR+POPCNT` similarity, `modal_flags`, `unknown_mask`, fixed-point `meter_ratios_q16`, and `pose_confidence_q16`; larger 10,000-bit HDC vectors remain strictly offline for corpus clustering). Skeleton sensors publish these as typed facts instead of each game inventing its own UI vocabulary.
- Evidence gate: the same state schema represents a W101 modal and a Minecraft inventory screen from recorded frames; `TickRubricFrame` hot-path generation allocates zero bytes; unknown/ambiguous UI is reported rather than guessed.
- Duplication: state vocabulary & fixed-shape digest only; `PROP-UI-TX-01` remains the transaction executor, `PROP-SENSOR-DEFAULT-01` the reader implementation.
- Status: released (`TickRubricFrame` in `maelstrom-core`, `UiWidgetKind`/`NormalizedScreenState` in `36375c00`, `MultiRadixStateFrame` in `multi_radix_frame.rs` (`8e2f4042`), plus in `de089ca4`: `CaRefractoryGrid64x64` `3×3` anti-double-click cooldown & target halos, `compute_jump_flood_sdf_64x64` `O(1)` UI hazard escape vectors, `compute_haar_wavelet_energy_64x64` `4×4` VLM zoom energy, `AerVisionTracker` neuromorphic `+1/-1/0` luma polarity in `delta_vision.rs`, `differential_lineage.rs` `±1` `O(Δ)` counterfactual/time-travel view, zero-JSON `#[repr(C)]` `MaelstromMultiRadixSummary` FFI export in `maelstrom-ffi`, and live `64×64` Patch-Aligned Grid painter in `crates/maelstrom-ide` `ArbiterTelemetry`).

**PROP-AFFORDANCE-01 — button and control relevancy from state and goal**
- Layer: decision / control. Extends `PROP-UI-STATE-01`, `PROP-FNREQ-01`, knowledge relationships, `JobCardSpec.Conditions/Filters`.
- Intent: publish which actions are *admissible now* given current screen state, active goal, resources and entity under attention; rank or suppress controls before a card requests them. Answers "which tool/weapon applies in this circumstance" from a compiled relationship lookup, not a model call.
- Evidence gate: for a recorded state, the admissible-action set matches the human trace; inadmissible requests are rejected by the router before dispatch.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-FNREQ-01` + `PROP-UI-STATE-01`** (admissibility is precondition + `KnowledgeRevisionIndex` filtering on `PROP-FNREQ-01` requests, not a separate engine).
- Status: folded into `PROP-FNREQ-01` + `PROP-UI-STATE-01` (2026-12-01 audit).

**PROP-MENU-GRAPH-01 — declarative menu topology and transitions**
- Layer: adapter data / navigation. Extends `PROP-ADAPTER-01` extension block, `PROP-UI-TX-01`, `decks.json`, `world_topology.json` patterns.
- Intent: store menus as nodes with entry trigger, exit/back action, expected state signature, transition edges and cost/retry bounds. Menu navigation becomes graph traversal with post-condition checks rather than per-game `if`-chains.
- Evidence gate: replay traverses two different menu graphs using the same executor and verifies each transition from observation.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-UI-TX-01`** as the declarative JSON input schema for `UiTransactionMachine`.
- Status: folded into `PROP-UI-TX-01` (2026-12-01 audit).

**PROP-SETTINGS-01 — settings profiles and graphical/control optimization**
- Layer: workspace / environment. Extends `PROP-ADAPTER-01` `local-override.toml`, backend context registry, `calib.json` / `hud-calib.json`, `PROP-FACTS-01`.
- Intent: capture the minimum game settings needed for stable perception and input — resolution, GUI/HUD scale, FOV, pointer-lock, keybinds, graphics preset — as a versioned profile with an immutable baseline and a machine-local override. Benchmarked presets become candidates, never automatic global changes.
- Evidence gate: changing a pinned setting either invalidates affected ROIs/verified bindings or replays successfully; unknown settings stay out-of-scope rather than being guessed.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-ADAPTER-01` + `PROP-WIN-EDGE-01`** (`calib.json`/`local-override.toml` in `PROP-ADAPTER-01`; DPI/HDR/pointer-lock checks in `PROP-WIN-EDGE-01`).
- Status: folded into `PROP-ADAPTER-01` + `PROP-WIN-EDGE-01` (2026-12-01 audit).

**PROP-ONBOARD-ATTACH-01 — universal packet-based attach/onboard command (`AttachPacket`)**
- Layer: onboarding / host. Extends `crates/maelstrom-platform/src/runner_main.rs` (`--run-host --slug --hwnd`, `--serve-pipe`), `deck_pipe_server.rs` (`adapter-select`, `connect`, `capture-open`, `preflight-window`, `adapter-validate`, `evaluate-sensors`, `host-tick`), `PROP-UX-ONBOARD-01` Studio pane, and `PROP-AUTOFILL-RUST-01`.
- Intent: replace today's multi-flag/command sequence with one self-contained `AttachPacket` descriptor (`PROP-PACKET-ONBOARD-01` and `PROP-UX-ONBOARD-01` wizard flow folded here), explicit **Run Profiles** (`dry_run | guarded_impl | promotion_wave`), a structured **Approval Packet** before any `Candidate -> Verified` promotion, and one command chain: discover/select adapter → verify target identity and build fingerprint → open WGC capture → evaluate typed facts from `hud-calib.json` → start synchronized demo recording → stop with `cleanup-verify` and terminal disposition (`complete | hard_block | cancelled`). Default `Observe` means zero input; `Play` requires a separate owner scope. Window discovery falls back to enumerated candidates matched against adapter identity rules, never a title guess.
- Suggested shape: `--onboard --slug <id> [--hwnd <h>] [--process <name>] --mode Observe|Play --profile dry_run|guarded_impl|promotion_wave --record <path> [--games-dir <dir>]`, plus pipe/MCP commands `onboard-start`, `onboard-status`, `onboard-stop`.
- Evidence gate: one report records identity, fingerprint, sensor health, candidate bindings, unbound entities, terminal disposition, and replay result; no live actuation until a human promotes the candidates.
- Duplication: composes existing commands; must not create a second host, recorder or controller. Absorbs `PROP-UX-ONBOARD-01` Studio wizard view; pairs with `PROP-ATTACH-01` and `PROP-AUTOFILL-RUST-01`.
- Status: implementing (`onboard_packet.rs`, `onboard_attach.rs`, `--onboard`, `onboard_attach_plan`, `onboard-start/status/stop`, and Studio `OnboardingWizardState` sync landed in `dfc8d63c`; live window attach soak pending).

**PROP-DEMO-TRACE-BRIDGE-01 — one synchronized demo interchange format**
- Layer: evidence / interchange. Extends `MaelstromSessionRecorder.cs`, `mimicry::GenericDemonstrationTrace`, `InputEvent`, `ObservationSnapshot`, and the Python envelope in `tools/skeleton_autofill.py`.
- Intent: define one session record carrying frames, input events, typed facts and receipts under a single session ID. Bridge the C# `record-session` JSONL path into the Rust trace format; add side-channel fields for intents, observed entities, sensor specs and deck IDs without breaking the existing serde shape. The Python envelope becomes a parity fixture, not a second canonical format.
- Evidence gate: a recorded session replays to the same observation/receipt sequence in C# and Rust, and `PROP-AUTOFILL-RUST-01` can consume it unchanged.
- Duplication: **MERGE CANDIDATE / folded_into `PROP-AUTOFILL-RUST-01`** (`SkeletonAutofillMeta` + JSONL compatibility loader in `skeleton_autofill.rs`).
- Status: folded into `PROP-AUTOFILL-RUST-01` (2026-12-01 audit).

**PROP-MPCK-CARTRIDGE-01 — Maelstrom Pack Cartridge (`.mpck`) v1 container, 7-stage typestate admission & strict `.si` v3 converter**
- Layer: pack container / provenance / admission. Extends `crates/maelstrom-core/src/{mpck.rs,mpck_si_bridge.rs,pack_store.rs,adapter_manifest.rs,virtual_patch.rs,permission_floor.rs,decision_record.rs}` and `crates/maelstrom-platform/src/{mpck_tools.rs,audit_chain.rs,runner_main.rs,deck_pipe_server.rs,mcp_host.rs}` (consolidating `PROP-PACK-ENVELOPE-01`, `PROP-TYPESTATE-ADMISSION-01`, `PROP-PROTECTED-REPLAY-01`, and `PROP-PACK-TOOLS-01`).
- Intent: define a versioned, zero-dependency, SHA-256-sealed portable `.mpck` v1 cartridge (`256`-byte little-endian `MpckHeader` with `0xA0..0xB8` manifest bootstrap framing and full 32-byte `0xB8..0xD8` canonical header SHA-256, plus 6 `deny_unknown_fields` JSON blocks: `identity`, `frozen`, `overlay`, `routines`, `evidence`, `audit`) where **competence travels together, but authority never does**:
  1. **7-Stage Zero-Cost Typestate (`Raw → IntegrityVerified → SchemaVerified → CapabilityVerified → ReplayVerified → Admitted → Active`):** Zero `execute_tick()` on any stage (`Active` exposes read-only typed getters only; `can_self_enable_play() == false`); `FLOOR_DENIED_ACTIONS` and `requested ⊆ granted ∩ PermissionPolicy::Allow` gate capabilities; raw OS tokens (`vk_`, `scancode`, `sendinput`, `click(`) are banned in `frozen`; `ReplayVerified` counts *only* `OutcomeLabel::ObservedVerified` records backed by complete `EvidenceChain` links; `Admitted` requires an explicit human/coordinator `MpckAdmissionRecord` and `ReviewDisposition::Approved` on overlay hunks.
  2. **Report-First Tooling & Workspace Compiler:** CLI (`--mpck inspect|verify|diff|replay|admit|pack|convert-si`), `RustJobDeckHost` (`mpck-inspect`, `mpck-verify`, `mpck-diff`, `mpck-pack-workspace`, `mpck-convert-si`), native `rmcp` tools (`mpck_inspect`, `mpck_verify`, `mpck_diff`, `mpck_pack_workspace`, `mpck_convert_si`), and Studio `mpck.verify` inspector.
  3. **Strict One-Way Aaroneous `.si` v3 Converter (`mpck_si_bridge.rs`):** Converts `SINT` v3 (rejecting legacy `v2` ambiguity), strips unmeasured `zero_allocation_verified`/`self_test` flags as non-evidence (`Candidate`/`Observe` only), keeps Block 1 SSM weights external as SPDX-tagged sidecar `MpckExternalBlobRef`s, and audits optional native sidecars against x86_64/AArch64 privileged opcodes (`syscall`, `sysenter`, `int 0x80`, `cli`, `sti`, `hlt`, `wrmsr`, `SVC`, `HVC`, `SMC`, `BRK`).
- Evidence gate: 7-stage typestate unit tests proving 1-bit tamper rejection, `FLOOR_DENIED_ACTIONS` rejection, raw-token-in-frozen rejection, `.si` v2 rejection & self-test stripping, and workspace `pack -> verify -> admit -> diff` roundtrip across CLI/pipe/MCP.
- Duplication: packages existing `PROP-ADAPTER-01`, `PROP-AUTOFILL-RUST-01`, `PROP-SCORE-01`, `PROP-SOAK-01`, and `PROP-SEC-01` contracts into one sealed file without creating a second runtime executor or permission engine; absorbs `PROP-PACK-ENVELOPE-01`, `PROP-TYPESTATE-ADMISSION-01`, `PROP-PROTECTED-REPLAY-01`, and `PROP-PACK-TOOLS-01`.
- Status: released (`mpck.rs`, `mpck_si_bridge.rs`, `mpck_tools.rs`, CLI `--mpck`, pipe `mpck-*` incl. `mpck-verify-sidecars`, MCP `mpck_*` incl. `mpck_verify_sidecars`, Studio `mpck.verify`, golden `games/w101` & `games/minecraft` compile/verify suites, and Build 5 external SHA-256/SPDX/WASM/native-opcode/ONNX sidecar preflight landed in `3ece1abd`/`147ee9a8`).

**PROP-RUST-ECOSYSTEM-01 — Staged Rust replacement catalogue (Tools, Offline Evidence & 4-Vector Runtime Candidates)**
- Layer: governance / tooling / offline evidence / runtime boundaries. Extends `docs/BLEEDING_EDGE_APPLICABILITY_MATRIX.md`, `docs/LEGACY_SURFACE_RETIREMENT_PLAN.md`, `tools/replay_scorecard.py` (parity in `crates/maelstrom-core/src/replay_scorecard.rs`), `crates/maelstrom-platform/src/wasm_adapter.rs`, and `crates/maelstrom-ffi/src/lib.rs`.
- Intent: consolidate all future Rust ecosystem replacements under **one** staged catalogue (not 20 separate proposals) with three strict tiers so Maelstrom captures Rust's full leverage without a dependency spree:
  1. **Tools-only (post-live-cutover):** `cargo xtask` migration of Python stdlib gates (`local_gate.py`, `check_*.py`) using `clap`/`toml`, plus `cargo-nextest`, `cargo-deny` (`deny.toml` landed), `cargo-audit`, `taplo`, `typos`, `insta`, `kani` (`#[cfg(kani)]` harnesses landed), `Verus`/`Creusot` (unbounded deductive verification), `Turmoil`/`MadSim` (multi-node async DST), `proptest`, `cargo-fuzz`, `miri`, `criterion`, `cargo-llvm-cov`, `rerun-io` + `mcap` (offline multimodal time-travel timeline viewer), and offline-only `duckdb`.
  2. **Offline evidence & analytics (never live authority):** Pure-Rust `replay-scorecard-v1` parity (`replay_scorecard.rs`), `parquet`/`arrow`, `polars`/`datafusion`, `Bevy` + `Rapier` (deterministic physics digital-twin capstone), and approved Tier-4 `ort`/`candle`/`burn`/`mistral.rs` (zero-Python local loopback multimodal serving) — strictly advisory, never bypassing `ObservedVerified` postconditions.
  3. **Runtime candidates requiring strict 4-vector admission (`kernel` requires `0/0/0/0`):** hot-path `#[repr(C)]` POD FFI frames (extending `MaelstromMultiRadixSummary`; never manual `unsafe impl Pod`), `CubeCL` (pure-Rust portable GPU compute shaders for WGC `64×64` patch hashing/tonemapping with scalar parity oracle), `faer` (pure-Rust SIMD linear algebra when profiled), WASI 0.3 / `.wit` async component contracts (`stream<T>`/`future<T>` shared with Aaroneous, designed before swapping transport), pure-Rust image kernels (`imageproc` in `control` ring), `Eclipse Zenoh` (parked until multi-host `Target VM ↔ LAN GPU Box ↔ Studio` mesh), and reviewed Windows-only diagnostics (`pelite` + offline `iced-x86` + existing `Win32ReadOnlyMemoryReader`; preserving Section E rejections of `opencv`, `goblin`, `capstone`, `memflow`, `read_process_memory`, and `tokio` in `kernel`).
- Evidence gate: every crate addition carries a recorded 4-vector verdict in Section `F.1`; pure-Rust `replay_scorecard.rs` matches `tools/replay_scorecard.py` on `tools/fixtures/replay_scorecard_baseline.json`.
- Duplication: consolidates future ecosystem replacements across `PROP-GOV-01`, `PROP-SCORE-01`, `PROP-PLUGIN-WASM-01`, `PROP-INVARIANT-01`, and `PROP-ORGANELLE-01` without replacing their runtime contracts.
- Status: implementing (catalogue recorded; `deny.toml`, `#[cfg(kani)]` harnesses, zero-dep property suites, `StoreLimitsBuilder` WASM limits, `AnytimeTickBudget`, `MultiViewAgreementGate`/`HardFlow`, `LoanedFramePool`, and pure-Rust `replay_scorecard.rs` parity landed; post-cutover `cargo xtask`, `rerun-io`/`mcap`, `CubeCL`, `mistral.rs`, `Verus`/`Creusot`, and WASI 0.3 `.wit` staged in Section `F.1`).

**PROP-UNIVERSAL-GOAL-01 — Universal Goal IR, Frozen 12-Verb Capability Vocabulary, Declarative `BuildSpec`, & `WorkspacePortfolioScheduler`**
- Layer: `kernel` (`crates/maelstrom-core/src/universal_goal.rs`), `control` (`RustJobDeckHost` pipe + `MaelstromMcpServer` read-only `Observe` tools, `.mpck` `BuildSpec` verification), and `maelstrom-w101` (`intent_decomposer.rs` typed lowering + `ExactIdentityRef` guard).
- Intent: unify cross-game goal decomposition, multi-phase construction specs, and multi-workspace/multi-wizard utility scheduling under **one** zero-dependency, game-neutral kernel contract (`UniversalGoal` → frozen 12-variant `CapabilityVerb` mapped onto `ontology.rs` → `BuildSpec` → `WorkspacePortfolioScheduler`) without spawning 4 separate proposal IDs or polluting `maelstrom-core` with game nouns.
- Hard invariants:
  1. `Custom` / unbound verbs always fail closed (`Rejected` or empty command list); every verb must bind to a verified adapter capability.
  2. Hard safety vetoes (`FLOOR_DENIED_ACTIONS`, Crown prompts, `Unknown` observed identity, recovery hold, lease conflict) execute strictly **before** utility scoring.
  3. Utility math (`value / clamp(time + energy + risk + uncertainty, >= 1e-3) + deadline + cooldown_readiness`) rejects non-finite inputs fail-closed, logs full term breakdowns, preserves the invariant that **failed attempts never consume cooldowns**, and enforces **strictly 1 active target/lease**.
  4. Advisory `SoftProfile` (learned/persisted preferences, energy/gear estimates) is strictly separated from live `ExactIdentityRef` and can never authorize a character switch, bank transfer, or irreversible mutation on its own.
- Evidence gate: pure-Rust unit tests proving the same kernel types express W101 (6-wizard circuit + stacked garden + gear distribution), Minecraft (multi-phase redstone wheat farm `BuildSpec`), and Dodge (bounded survival interval) at `0/0/0` GlassBox (`#![forbid(unsafe_code)]`), plus read-only `Observe` pipe/MCP endpoints and W101 `IntentDecomposer` identity-gated lowering.
- Duplication: consolidates universal goal IR, capability verbs, declarative `BuildSpec`, and portfolio utility scheduling into one epic extending `PROP-PLC-01`, `PROP-FNREQ-01`, `PROP-ADAPTER-01`, and `PROP-DURABLE-SCHED-01` (no physical-robot or coding-agent adapters in scope).
- Status: released (`PROP-UNIVERSAL-GOAL-01`: `universal_goal.rs`, `build-spec-validate` / `portfolio-schedule-eval` pipe+MCP tools, `.mpck` `BuildSpec` + capability-binding verification, W101 `IntentDecomposer` identity-gated lowering, and Stages 1–4 `maelstrom-w101` extraction with `--no-default-features` game-neutral isolation landed on `maelstrom/rust-architecture-v1`).

### C2 — Control and perception

**PROP-STEER-01 — filtered discrete-time controller behind `SteeringCommand`**
- Layer: steering. Extends `MaelstromNavigation/src/steering.rs` pure-pursuit geometry; keeps `{ forward, turn, speed }` contract.
- Intent: add a stateless filtered controller for the geometric error, plus a `kinematic_profile` (`holonomic` vs `turn_radius` with `min_turn_radius` and `requires_forward_throttle` for non-holonomic avatars/vehicles like *The Isle*). Dependency `discrete_pid` `0.3.0` (integrated in `f4ede388`).
- Topology: D-term low-pass via `filter_tc`, output clamping via `output_min`/`output_max`, strict causal integrator. Derivative-on-measurement is correct for discrete waypoint hops but wrong for a continuously sliding pure-pursuit target; choose per setpoint continuity.
- Evidence gate: synthetic step/jitter replay plus paired-trace comparison against committed pure pursuit; no claim of bit-for-bit determinism until a replay harness proves it.
- Duplication: existing `PurePursuit` already has lookahead and ~4.5° deadband; extend, do not replace.
- Status: implementing (`discrete_pid` `0.3.0` was integrated in `discrete_control.rs` via `f4ede388`; `DiscretePidWrapper` had no caller and duplicated `FilteredPid`, so the module and dependency were removed 2026-12-02 (`FilteredPid` is the one PID); offline paired-trace stage reached 2026-12-02: `FilteredPursuit` (`FilteredPid` + `KinematicProfile` behind `SteeringCommand`) in `MaelstromNavigation/rust/core_steering.rs`, plus a fix to `select_lookahead_point`, which targeted already-passed vertices. `crates/maelstrom-core/tests/steering_paired_trace.rs` replays 4 recorded Bastion segments: all controllers pick the recorded turn key. Under measured physics (552 u/s, 1.52 rad/s yaw) the filtered controller has about 6% lower peak cross-track than pure pursuit and the same number of turn flips. Not wired into a card; live comparison pending).

**PROP-DRIVE-01 — supervisory drive modes and stagnation proxy**
- Layer: drive. New module; consumes `Pose2D`/`SteeringCommand`, frame ROI and scheduler lease.
- Intent: `Go` / `Slow` / `Recover` / `Escape` gating with bounded dwell; forward-progress score from sparse lower-center ROI optical flow. Dependency `optical-flow-lk` `0.6.0` with `TrackerContext::with_capacity` (integrated in `f4ede388`).
- Evidence gate: tune threshold and dwell against labeled "stuck" vs "low-texture floor" replay segments before any live recovery.
- Duplication: overlaps `FrozenFrameWatchdog` (detection only) and `ManualCaptureController` (pause/resume, different axis); reuse both, do not reimplement.
- Status: implementing (`optical-flow-lk` `0.6.0` + `DriveSupervisor` in `5fc64066`/`f4ede388` + `FlowMotionClass` `StuckHighTexture` vs `LowTextureUncertain` classifier & synthetic replay fixtures in `optical_flow.rs`; live capture tuning pending).

**PROP-WATCHDOG-01 — first-class card watchdogs and typed escalation**
- Layer: cards / scheduler. Extends `crates/maelstrom-core/src/{windowed_watchdog.rs,ach_diagnosis.rs,negative_contracts.rs}`, `JobCardSpec`, `SubDeckOperation`, scheduler receipts.
- Intent: upgrade `CardWatchdog` to a hardware-style **Windowed Watchdog** (both `min_duration_ms` to catch suspiciously fast skipped screens/dropped clicks and `max_duration_ms` for hangs), recovery count, progress timeout, and DevOps **Circuit Breakers** (`Closed` / `Open` / `Half-Open` after 3 consecutive sensor/VLM/card failures); `EscalationPolicy` allows fallback card or VLM escalation where VLM returns only a validated card ID (absorbs `PROP-CALLOUT-01` bus event shape and `PROP-BELIEF-01` entropy trigger).
- Evidence gate: watchdog trip and recovery reset replay deterministically; unknown card ID or timeout falls back to a deterministic safe card.
- Duplication: `JobCardSpec` already has `AttemptLimit`, `CooldownSeconds`, `Runs`; amend it rather than adding a parallel timer. Overlaps `PROP-NEURAL-VLM-01` at the escalation boundary.
- Status: implementing (`windowed_watchdog.rs` & `ach_diagnosis.rs` in `9b40a024`, `VisionCircuitBreaker` in `484c5990`, and `CardScanSupervisor` + `EscalationCallout` + `resolve_escalation_response` + `DurableOperationScheduler::run_guarded_card_scan` + `watchdog-escalate` in `b3126b3d`; C#/Python schema parity pending).

**PROP-ORACLE-01 — Bedrock telemetry calibration sidecar**
- Layer: calibration only. New dev/sidecar crate; no runtime `PoseObserver` dependency.
- Intent: record blind runtime stream alongside `@minecraft/server-net` ground truth; score steering overshoot, stagnation-proxy correlation and watchdog duration distribution offline.
- Evidence gate: sidecar injects nothing, modifies no traffic, sends no data anywhere; output is a derived artifact with source hashes.
- Duplication: `games/minecraft/calib.json` has static `pose_gain`, `pose_deadband`, `yaw_deg` seeds; this extends them, not replaces the runtime observer.
- Status: parked (Tier 4 dev sidecar; no Bedrock integration exists today).

**PROP-CAPTURE-01 — low-latency capture path**
- Layer: capture. Extends `crates/maelstrom-platform/src/wgc_capture.rs`, `CaptureProvider.cs`, `CaptureFramePublisher.cs`, `WindowObserver`.
- Intent: evaluate DXGI / Windows Graphics Capture and a measured capture-to-input budget.
- Evidence gate: measured p50/p95 latency on the actual machine; documented cancellation and cleanup behavior.
- Duplication: **MERGE CANDIDATE / superseded_by `PROP-WIN-EDGE-01`** (`wgc_capture.rs` landed in `5d2c0a90`; remaining `maelstrom_create_live` GDI→WGC cutover & resize recovery tracked in `PROP-WIN-EDGE-01`).
- Status: superseded_by `PROP-WIN-EDGE-01` (`wgc_capture.rs` landed in `5d2c0a90`).

**PROP-GAMEPAD-01 — gamepad provider**
- Layer: action. Extends `DesktopInputActuator` / adapter action provider.
- Intent: add a gamepad input provider behind the same single-owner lease.
- Evidence gate: parity tests for press/hold/release and focus loss; no new game-specific authority.
- Duplication: no existing gamepad code; do not confuse with mouse steering.
- Status: parked.

**PROP-KILLSWITCH-01 — hardware kill switch**
- Layer: safety. Extends existing hard-stop key, pause/stop latches and lease release.
- Intent: evaluate a true hardware-level cutoff.
- Evidence gate: must not evade user takeover; must work when the host stalls on capture readback.
- Duplication: software hard stop exists; this is an addition, not a replacement.
- Status: parked.

### C3 — Neural and learned components

All neural entries are advisory-only. Learned output is a candidate fact under trust bounds, never executive authority. No model is installed, fine-tuned or benchmarked in this repo.

**PROP-NEURAL-PERCEPT-01 — local perception assist**
- Layer: perception. Extends OCR/template ROI pipeline.
- Intent: small ONNX detector or segmenter for messy UI states and HUD regions where deterministic readers fail.
- Evidence gate: replay corpus comparison against existing OCR/template baseline; confidence, provenance and unknown-state treatment preserved.
- Duplication: overlaps `PROP-DRIVE-01` optical flow only in feature extraction; keep separate consumers.
- Status: proposed; dependency unapproved. (superseded_by: PROP-ORGANELLE-01 — merged in C0 triage)

**PROP-NEURAL-POLICY-01 — bounded behavior cloning with action chunking**
- Layer: decision. Extends recorded `(frame, input, observation)` traces and replay harness.
- Intent: one small policy (e.g., compact diffusion/flow-matching student) for a high-variance gap such as a single minigame or combat choice, predicting short horizon action chunks (`k` steps) from our own synchronized recordings, after spatial grounding (`GameAdapterSkeleton` / `MaelstromRoiSpec`).
- Evidence gate: offline replay accuracy and perturbation resilience against labeled traces before any candidate fact publication; no live dispatch.
- Duplication: reuses `mimicry.rs` recorder and replay; must not create a second recorder.
- Status: proposed; no training pipeline exists. (superseded_by: PROP-ORGANELLE-01 — merged in C0 triage)

**PROP-NEURAL-VLM-01 — event-triggered VLM supervisor**
- Layer: reasoning. Extends `PROP-WATCHDOG-01` escalation boundary.
- Intent: VLM (e.g., self-hosted `UI-TARS` local weights) receives keyframe, active card ID, failure reason and valid next card IDs; returns `{ selected_card, reason }` validated against a scheduler allowlist.
- Evidence gate: unknown ID or timeout falls back to a deterministic safe card; VLM never emits raw keys or coordinates.
- Duplication: **MERGE CANDIDATE** with the escalation half of `PROP-WATCHDOG-01`. Keep `PROP-WATCHDOG-01` as the runtime contract and this ID as the provider implementation.
- Status: proposed; no VLM endpoint qualified. (superseded_by: PROP-ORGANELLE-01 — merged in C0 triage)

## D. Duplication watch

| Primary | Overlaps | Decision |
| --- | --- | --- |
| `PROP-STEER-01` | existing `PurePursuit` | Extend geometry with controller; do not fork steering. |
| `PROP-DRIVE-01` | `FrozenFrameWatchdog`, `ManualCaptureController` | Reuse detection and pause latches; add only mode gating. |
| `PROP-WATCHDOG-01` | `JobCardSpec` timers, `PROP-NEURAL-VLM-01` | Amend card schema; VLM entry is provider only. |
| `PROP-ORACLE-01` | `games/minecraft/calib.json` | Static seeds stay; sidecar adds measured ground truth. |
| `PROP-CAPTURE-01` | `CaptureProvider.cs`, `CaptureFramePublisher.cs` | Compare before replacing; cancellation fix is prerequisite. |
| `PROP-ADAPTER-01` | `PROP-WATCHDOG-01` schema versioning | Shared version field, separate responsibilities. |
| `PROP-SCORE-01` | `PROP-WATCHDOG-01` evidence gates | Measurement vs runtime; keep separate. |
| `PROP-EMULATION-01` | `PROP-ACTUATION-01`, `SafeInputActuator` | Actuator profile & cursor-lock guard only; single owner stays. |
| `PROP-UI-TX-01` | `W101MenuRecognition.cs`, `PROP-WATCHDOG-01` | Consolidate modal loop; reuse watchdog retry bounds. |
| `PROP-SENSOR-DEFAULT-01` | `MaelstromRustBridge.TryFindTemplateBgra` | Wire existing FFI/OCR readers as skeleton defaults. |
| `PROP-COSTING-01` | `WorldTopologyPack.blocked_edges`, `costmap.rs` | Extend with soft dynamic penalties; one graph engine. |
| `PROP-TRACK-01` | `PurePursuit` target input | Smooth & predict targets ahead of steering; one actuator. |
| `PROP-INVARIANT-01` | `PROP-SCORE-01` | Fuzzing & perturbation replay vs scorecard measurement. |
| `PROP-DISTILL-01` | `MaelstromSessionRecorder`, `mimicry.rs` | Reuse existing recorders to stage `Candidate` skeleton items. |
| `PROP-COPILOT-01` | `GameInputLease`, `MaelstromHostLifecycle` | Assist tier on existing scheduler; never a second owner. |
| `PROP-AUDIO-REFLEX-01` | `audio_cue.rs`, `ProcessAudioCapture` | Extend existing audio cue pipeline; no mic fallback. |
| `PROP-SPATIAL-01` | `NavigationConductor`, `MaelstromNavigation` | Pluggable spatial providers under one steering contract. |
| `PROP-UIA-DESKTOP-01` | `GameAdapterSkeleton` `adapter_hook` | UIA-first for native Windows apps, ROI fallback for games. |
| `PROP-KNOWLEDGE-INGEST-01` | `combat_knowledge.json`, `world_topology.json` | Offline wiki/guide compiler only; zero runtime network. |
| `PROP-PLC-01` | `JobDeckForm`, `SubDeckOperation` | Glass-box rung editor on existing `JobDeck`; no black-box cards. |
| `PROP-ABI-GATE-01` | `PROP-ADAPTER-01`, `local_gate.py` | FFI ABI + cross-language parity checks in local gate. |
| `PROP-WIN-EDGE-01` | `CaptureProvider`, `SafeInputActuator` | HDR/UIPI/device-lost guards on existing OS boundary. |
| `PROP-SOAK-01` | `GameInputLease`, `MaelstromSessionRecorder` | Panic-safe release, flight-recorder ring, 1-click repro bundler & soak telemetry. |
| `PROP-SEC-01` | `PROP-WATCHDOG-01`, `w101_ui_tree.py` | Strict schema denial, OCR/path isolation, LAN mTLS/SHA-256 & replay purge. |
| `PROP-ADAPTER-01` | `PROP-CONTROL-PATTERN-01`, `PROP-PORTAL-WS-01`, `PROP-ABI-GATE-01` | Consolidated in C0: one canonical 5-block manifest & parity contract. |
| `PROP-ACTUATION-01` | `PROP-EMULATION-01`, `PROP-INPUT-HYGIENE-01` | Consolidated in C0: one actuation, MJT/AIMD & scan-code hygiene boundary. |
| `PROP-SENSOR-DEFAULT-01` | `PROP-SENSOR-INVARIANT-01`, `PROP-UIA-DESKTOP-01`, `PROP-STATEHASH-01` | Consolidated in C0: one default OCR/UIA/Lab-HSV/pHash perception stack. |
| `PROP-HYSTERESIS-01` | `PROP-CV-PATCH-01` | Consolidated in C0: unified signal hysteresis, allostasis & `CV`/`Gate` DSP layer. |
| `PROP-PLC-01` | `PROP-PACKML-01`, `PROP-INTENT-01`, `PROP-SAFETY-REV-01` | Consolidated in C0: 3-Phase Scan, PackML, `GoalIntent` LIFO & `ReversibilityTier`. |
| `PROP-WATCHDOG-01` | `PROP-ACH-01`, `PROP-ACTIVE-INF-01`, `PROP-SIMPLEX-01` | Consolidated in C0: Windowed Watchdog → ACH → VoI probe → Simplex gate. |
| `PROP-DRIVE-01` | `PROP-VIO-SYNTH-01` | Consolidated in C0: `FlowROI` stagnation + Synthetic-IMU VIO & EKF handover. |
| `PROP-COSTING-01` | `PROP-SPATIAL-01` | Consolidated in C0: dynamic edge impedance + pluggable spatial providers. |
| `PROP-ORGANELLE-01` | `PROP-NEURAL-PERCEPT-01`, `PROP-NEURAL-POLICY-01`, `PROP-NEURAL-VLM-01`, `PROP-JEPA-01` | Consolidated in C0: single 5-Tier "Compiled Intelligence" ladder. |
| `PROP-DISTILL-01` | `PROP-KNOWLEDGE-INGEST-01`, `PROP-FOUNDRY-01` | Consolidated in C0: unified offline distillation & `.wasm` Foundry pipeline. |
| `PROP-FNREQ-01` | `PROP-PLC-01` `GoalIntent`, `PROP-FACTS-01`, `PROP-ACTUATION-01` | Card-facing request contract only; reuse the existing intent, fact and actuation layers. |
| `PROP-CALLOUT-01` | `PROP-M2M-BUS-01`, `PROP-WATCHDOG-01`, `PROP-NEURAL-VLM-01` | Typed events on the existing bus; VLM is a subscriber, never an alternate watchdog. |
| `PROP-SKILLREG-01` | `PROP-FACTS-01` (`resolve_inherited_skills`) | Duplicate: superseded by `PROP-FACTS-01`; keep only as registry-mechanism note. |
| `PROP-AUTOFILL-01` | `PROP-DISTILL-01`, `mimicry.rs` recorder | Generate `Candidate` skeleton JSON from existing traces; do not add a second recorder or learner. |
| `PROP-KNOWLEDGE-BIND-01` | `PROP-KNOWLEDGE-INGEST-01`, `PROP-DISTILL-01`, `PROP-FACTS-01` | Runtime consumer of the compiled index; knowledge ingest and fact definitions stay upstream. |
| `PROP-AUTOFILL-RUST-01` | `PROP-AUTOFILL-01` Python tool, `mimicry.rs`, `knowledge_index.rs` | Canonical Rust path; Python tool becomes parity oracle, not a second implementation. |
| `PROP-ONBOARD-ATTACH-01` | `PROP-ATTACH-01`, `PROP-UX-ONBOARD-01`, `PROP-AUTOFILL-RUST-01` | One command chain over existing primitives; no second host, recorder or controller. |
| `PROP-DEMO-TRACE-BRIDGE-01` | `PROP-DISTILL-01`, `PROP-KNOWLEDGE-BIND-01`, Python envelope | One canonical session record; Python format stays a parity fixture only. |
| `PROP-UI-STATE-01` | `PROP-UI-TX-01`, `PROP-SENSOR-DEFAULT-01` | Vocabulary only; transaction execution and OCR/template readers remain separate. |
| `PROP-AFFORDANCE-01` | `PROP-FNREQ-01`, `PROP-KNOWLEDGE-BIND-01`, `JobCardSpec` conditions | Relevance filter on existing requests; no second decision engine. |
| `PROP-MENU-GRAPH-01` | `PROP-UI-TX-01`, `PROP-ADAPTER-01` extension block | Declarative graph consumed by the existing modal executor. |
| `PROP-SETTINGS-01` | `PROP-ADAPTER-01` overrides, `calib.json`, `PROP-CAPTURE-01` | Versioned profile data; HDR/pointer-lock guards stay in the capture/actuation layers. |
| `PROP-GLASSBOX-01` | `PROP-SUPPLY-01`, `PROP-GOV-01`, `AGENTS.md` | Mechanical profiles, `native-policy.toml`, dep-direction, `/// hot_path` & baseline ratchets; `PROP-SUPPLY-01` folded into `PROP-GLASSBOX-01` + `PROP-GOV-01`. |
| `PROP-AUTOFILL-RUST-01` | `PROP-AUTOFILL-01`, `PROP-KNOWLEDGE-BIND-01`, `PROP-DEMO-TRACE-BRIDGE-01` | Consolidated in C0.5: single Tier-1 Rust autofill + DB→index + trace interchange slice emitting `CandidatePatchSet`. |
| `PROP-ONBOARD-ATTACH-01` | `PROP-UX-ONBOARD-01`, `PROP-PACKET-ONBOARD-01` | Consolidated in C0.5: `AttachPacket` backend + `OnboardingWizardState` Studio view. |
| `PROP-WIN-EDGE-01` | `PROP-LIFECYCLE-01`, `PROP-CAPTURE-01`, `PROP-SETTINGS-01` | Consolidated in C0.5: UIPI/DPI/HDR preflight, HWND rebind, and `maelstrom_create_live` GDI→WGC cutover. |
| `PROP-UI-TX-01` | `PROP-MENU-GRAPH-01`, `PROP-DAG-RAG-01` | Consolidated in C0.5: declarative menu-graph data consumed directly by `UiTransactionMachine`. |
| `PROP-FNREQ-01` | `PROP-AFFORDANCE-01`, `PROP-UI-STATE-01` | Consolidated in C0.5: admissibility evaluated via `PROP-FNREQ-01` preconditions + `KnowledgeRevisionIndex`. |
| `PROP-WATCHDOG-01` | `PROP-CALLOUT-01`, `PROP-BELIEF-01` | Consolidated in C0.5: `escalation.request` payload & entropy trigger folded into `PROP-WATCHDOG-01`. |
| `PROP-SOAK-01` | `PROP-QOS-GOV-01`, `audit_chain.rs` | Consolidated in C0.5: `ResourceGovernor` + hash-chained session audit log verified under 4-hr soak. |
| `PROP-GATE-SFW-01` | `PROP-VAULT-ENC-01`, `PROP-SINK-MATURE-01` | Consolidated in C0.5: opt-in mature vault/sinks parked behind `PROP-GATE-SFW-01` Tier 4 feature gates. |
| `PROP-MPCK-CARTRIDGE-01` | `PROP-ADAPTER-01`, `PROP-DISTILL-01`, `pack_store.rs`, Aaroneous `.si` | Sealed 6-block `.mpck` container + 7-stage typestate admission + `.si` v3 converter; folds `PROP-PACK-ENVELOPE-01`, `PROP-TYPESTATE-ADMISSION-01`, `PROP-PROTECTED-REPLAY-01`, and `PROP-PACK-TOOLS-01` with zero `execute_tick`. |
| `PROP-UNIVERSAL-GOAL-01` | `PROP-PLC-01`, `PROP-FNREQ-01`, `PROP-ADAPTER-01`, `PROP-DURABLE-SCHED-01` | Consolidated universal goal IR, frozen 12-verb capability vocabulary, declarative `BuildSpec`, `SoftProfile` fence, and `WorkspacePortfolioScheduler` in `maelstrom-core`; avoids 4-ID sprawl. |

## E. Parked or rejected

- **Strict black-box-only rule.** Rejected as a universal claim: the owner's reviewed W101 client-side exception permits scoped reads under the single scheduler. Portable screen/audio baseline stays the default; structured state is optional and must not be reported as screen-only proof.
- **One VLM at 30–60 Hz driving actuation.** Rejected: latency, token cost and authority violation.
- **Gamepad-first control.** Parked: no provider exists; keyboard/mouse is the baseline.
- **Hardware kill switch as a near-term feature.** Parked: software hard stop and lease release exist; capture readback can still stall.
- **"Drop-in universal port" claims.** Parked until adapter contracts are admitted across games.
- **A second raw key table inside each game adapter.** Rejected: archetype defaults plus per-game overrides belong in `PROP-KEYMAP-01`; adapters bind and verify intents, they do not duplicate the keyboard vocabulary.
- **A separate skill resolver epic.** Parked/superseded by `PROP-FACTS-01`; see `PROP-SKILLREG-01`.
- **Replacing `OperationScheduler`/`MaelstromDataHub` with `dora-rs` or `iceoryx2` middleware.** Parked: full IPC rewrite is unnecessary churn when `frame_ring.rs`, `MaelstromRustBridge`, and `JobDeckWire` already exist; adopt their *patterns* (golden `.drec`-style assertion replay and zero-copy ring discipline) instead.
- **Heavy document-VLM OCR (`GLM-OCR`, `DeepSeek-OCR 2`, `olmOCR 2`, `Docling`, `Marker`) in live runtime.** Rejected for HUD crops: built for multi-column PDFs/LaTeX/handwriting and burn too much VRAM/latency; use classic `PP-OCRv5` (via Rust `ort`) + Windows OCR instead.
- **External agent/research harnesses (`Agent S3`, `CUA`, `DeerFlow 2.0`, `deepagents`, `STORM`) as runtime backbones.** Rejected/parked: Maelstrom's `OperationScheduler` + `JobObjectGuard` + `GameInputLease` already own runtime execution; borrow only patterns (`OpenAdapt` demo-to-deck, `UFO²` hybrid UIA, `Local Deep Research` offline-only wiki prep).
- **Generic OS I/O & screen-capture crates (`enigo` `0.6.1`, `rdev` `0.5.3`, `scrap` `0.5.0`, `screenshots` `0.8.10`, `xcap` `0.9.11`, `nokhwa` `0.10.11`).** Rejected as dependencies (API reference only): they lack Maelstrom's `GameInputLease`, hardware scan-code, `dwExtraInfo` self-exemption, focus/cursor-lock, and cleanup-verification invariants; keep our own `windows` `0.59` boundary (`WgcCaptureSession`, `WasapiLoopbackPump`, `LlHookThreadGuard`, `SafeInputActuator`).
- **`opencv` `0.102.0` in the production runtime.** Rejected: heavy C++/clang native toolchain and hot-loop overhead; use pure-Rust `maelstrom-reflex` + `imageproc` `0.27.0` for cheap ROI preprocessing and `ort` for optional ONNX heads.
- **`goblin` `0.10.7`, `capstone` `0.14.0`, `lief` `1.0.0`, `gimli` `0.34.0`, `addr2line` `0.27.1`, `symbolic` `14.0.0-alpha.5` in runtime.** Rejected as redundant: on Windows, `pelite` `0.10.0` (zero-alloc PE) and `iced-x86` `1.22.0` (pure-Rust x86-64 offline research only) + `tracing` `0.1.44`/`repro_bundle.rs` cover Windows without C bindings or ELF/DWARF bloat.
- **`extism` `1.41.0` & `imagehash` `0.3.0`.** Rejected as redundant: `wasmtime` `51` (`WasmAdapterHost`) is already integrated (`PROP-PLUGIN-WASM-01`), and `crates/maelstrom-core/src/state_hash.rs` already computes zero-dep `<1 ms` 8×8 edge-grid pHashes.
- **`memflow` `0.2.4` & `read_process_memory` `0.3.0`.** Rejected as redundant/unsafe-scope: `crates/maelstrom-platform/src/client_memory.rs` (`Win32ReadOnlyMemoryReader`) already wraps `windows` `0.59` strictly read-only under our scheduler and `TargetIdentityRule`.
- **`kalman-filter` `0.1.2` (immature), `rstar` `0.14.0` (premature at `O(10–50)` entities/tick), and `cron`/`tokio-cron-scheduler`/`flume`/`crossbeam`/`rayon` runtime additions.** Rejected/deferred: constant-velocity Kalman math will be extracted clean-room behind `PROP-TRACK-01`; `durable_scheduler.rs`, `rtrb`, and `tokio` already cover scheduling and queues.
- **`azalea-rs/azalea` (`0.16.0+mc26.1`) as a runtime path.** Rejected as runtime path (protocol/domain reference only): `azalea` operates at protocol/client level, whereas Maelstrom's baseline is strictly UI-only (and the W101 client-side exception does not cover Minecraft).
- **OFDM / QAM visual color constellations + Gray-coded Reed–Solomon FEC on same-host IPC.** Parked for cross-VM / lossy video (`Parsec`/`Moonlight`/`OBS`) channels only: single-host `WinSta0\Default` `rtrb`, `ArcSwap`, RGBA memory, and named pipes are already bit-exact lossless.
- **Delta-CRDTs over `RW` proposal slots on single-host runtimes.** Parked under multi-host LAN mesh (`PROP-SEC-01` / `PROP-M2M-BUS-01`): single-host Maelstrom enforces one deterministic writer (`GameInputLease` + `Ring0TruthWriter`) so concurrent lock-free state convergence is unnecessary unless splitting `Target VM <-> LAN GPU Box <-> Studio` across machines.
- **External `differential-dataflow` / `timely` runtime crates & continuous Lenia CA physics.** Rejected in favor of zero-dependency `differential_lineage.rs` (`±1` `O(Δ)` fact deltas without `timely` worker threads) and `CaRefractoryGrid64x64` (`3×3` discrete bitwise cooldown/halo pass).

## F. Agent decisions, coordinator routing and owner-scope gates

| Gate | Meaning |
| --- | --- |
| `agent-decided` | Routine technical choice (schema, module split, algorithm, test strategy) made and recorded by the agent |
| `agent-approved dependency` | 4-vector verdict passes (`0/0/0/0` in `kernel`); dependency may be added inside claimed scope |
| `coordinator-routing` | Claim path conflict, workstream ordering, or duplication decision |
| `owner-scope required` | Live actuation, install, external account action, or mission/boundary change |
| `rejected` | Boundary violation or failed evidence gate |

1. `optical-flow-lk` `0.6.0` is integrated (`f4ede388`). `discrete_pid` `0.3.0` was integrated there and removed 2026-12-02: its only user, `DiscretePidWrapper`, had no caller and duplicated `FilteredPid`; `ort` `2.0.0-rc.9` (`load-dynamic`) is already in `crates/maelstrom-reflex/Cargo.toml`; Wave 4 external neural crates and model weights (`Burn`, `RF-DETR`/`PP-OCRv5` weights, `OxiZ`, Operator SLM) are parked until their Section `F.1` dependency verdict and offline evidence gate are scheduled under a claimed task.
2. Decide (`agent-decided`) whether `PROP-WATCHDOG-01` amends `JobCardSpec` in place or introduces a versioned companion schema with C#/Python parity.
3. Name the workstream owner (`coordinator-routing`) and evidence gate (`agent-decided`) for live replay scorecard thresholds beyond the CI baseline fixture.
4. Decide (`agent-decided`) whether the VLM diagnostic provider runs locally, on the LAN box, or stays offline research.
5. Remaining offline/live boundary (`owner-scope required`): all offline gates pass; live `Play` qualification (`WinSta0\Default`) requires explicit owner scope, while read-only `Observe` verification follows `docs/BUNDLE_3D1_OBSERVE_RUNBOOK.md`.
6. The three post-C0 entries (`PROP-FNREQ-01`, `PROP-CALLOUT-01`, `PROP-SKILLREG-01`) are not in the four-wave roadmap. Coordinator must decide whether to fold them into existing epics or schedule them; `PROP-SKILLREG-01` is already marked superseded.
7. The six learning/state slices (`PROP-AUTOFILL-01`, `PROP-KNOWLEDGE-BIND-01`, `PROP-UI-STATE-01`, `PROP-AFFORDANCE-01`, `PROP-MENU-GRAPH-01`, `PROP-SETTINGS-01`) are data/contract proposals only. Decide whether they become new workstreams or are folded into `PROP-DISTILL-01`, `PROP-DRIVE-01`, `PROP-UI-TX-01` and `PROP-ADAPTER-01`. None grants automatic promotion of learned output to `Verified`.
8. `PROP-AUTOFILL-RUST-01` is the canonical path after the Rust-canonical audit (`skeleton_autofill.rs` landed in `f3fe1cf4`); `tools/skeleton_autofill.py` was removed 2026-12-02 after recorded field-level parity (`autofill_python_parity.rs`).
9. Coordinator-owned drift recorded in `docs/RUST_FIRST_AUTOFILL_DIRECTION.md` is synced across `PRODUCT.md`, `INDEX.md`, `ADR_MAELSTROM_INDEPENDENT.md`, `RUST-PORT-AUDIT-30.md`, and `RUST_MIGRATION_PROGRESS.md` (**101** `RustJobDeckHost` pipe commands, **51** `rmcp` tools, **0/0** workspace-wide `unwrap_expect` & `undocumented_unsafe` in `tools/glassbox_baseline.json`, `deny.toml` + CI supply-chain gate, zero-dep property/fuzz invariant suites, `AnytimeTickBudget` + `UQ-DAAAM`/`HardFlow` + `LoanedFramePool` + `replay_scorecard` parity, Stage `R0` retirement plan, `Bundle 3D-1` operator runbook, and `0` unstamped commits on `local_gate.py --audit`).
10. The universal onboard flow (`PROP-ONBOARD-ATTACH-01`) and demo interchange (`PROP-DEMO-TRACE-BRIDGE-01`) are proposals only. Decide whether they become one workstream or are folded into `PROP-ATTACH-01` and `PROP-DISTILL-01`, and confirm that no `Play` onboarding occurs without fresh owner scope.
11. **Agent-approved Rust crate candidates under the 4-vector rubric (`alloc/ambient/abi/safety`, recorded in `F.1` per `AGENTS.md`):** `pelite` `0.10.0` (read-only PE build fingerprinting under `PROP-ATTACH-01`), `imageproc` `0.27.0` (pure-Rust ROI normalization/morphology/thresholding under `PROP-FACTS-01`/`PROP-SENSOR-DEFAULT-01`), `iced-x86` `1.22.0` (strictly offline, read-only dev research for struct/signature verification under the W101 boundary — never in production runtime, never packet/file modification), and `candle-core` `0.11.1` (lighter pure-Rust Wave 4 alternative to `burn` under `PROP-ORGANELLE-01`, kept strictly as a bounded candidate-fact provider). Also track `egui` `0.29 → 0.37` and `egui_tiles` `0.10 → 0.18` as a separate future Studio major-version upgrade once Rust Studio UI stabilizes.
12. **Reference-only study shortlist (not `Cargo.toml` additions unless explicitly promoted through the 4-vector gate):** `azalea-rs/azalea` `0.16.0+mc26.1` (Minecraft domain/protocol oracle reference only, never runtime path), `rustdesk/rustdesk` (Windows WGC/DPI/HDR/UIPI/reconnect patterns for `PROP-WIN-EDGE-01`/`PROP-LIFECYCLE-01`), `tract` `0.23.11` (self-contained pure-Rust ONNX/TF comparison alongside `ort`), `object` `0.41.0` & `pdb` `0.8.0` (offline read-only binary/symbol research), `polars` `0.55.2` / `datafusion` `56.0.0` / `linfa` `0.9.0` / `smartcore` `0.7.0` (offline corpus analysis once replay datasets outgrow SQLite WAL + `replay_scorecard.py`), and `petgraph` `0.8.3` / `pathfinding` `4.17.0` (only when menu/topology graphs outgrow zero-dep `maelstrom-core`).
13. **Separate non-blocking doc & cross-repo `Aarogaming` contract folding already triaged into existing epics (zero new `PROP-*` IDs added; 58-ID proposal sprawl and stubbed reference prototypes explicitly excluded):** `PROP-GLASSBOX-01` consolidates crate profiles, dependency-direction gates, `native-policy.toml` C/`links` boundary audit, `/// hot_path` / `// SAFETY:` / `// INFALLIBLE:` checks, and baseline ratchets (`tools/check_glassbox.py`); `PROP-PACKET-ONBOARD-01` and `Workbench` Approval Packets / Run Profiles (`dry_run | guarded_impl | promotion_wave`) are folded into `PROP-ONBOARD-ATTACH-01`; `Merlin`/`Guild` Operation Envelope v1 (`correlation_id`, `causation_id`, `idempotency_key`, `Deprecation`/`Sunset`) is folded into `PROP-FNREQ-01` and `PROP-M2M-BUS-01`; `Library` single-writer control/data-plane ownership and `MyFortress` `*.example.json` vs `*.sample.json` config hygiene are folded into `PROP-ADAPTER-01` and `PROP-GOV-01`; `AndroidApp` stream start/stop lifecycle bounds and redacted-by-default export are folded into `PROP-SOAK-01` and `PROP-SEC-01`; `PROP-MODE-TRIPLE-01` (`Nominal`/`Degraded`/`SafeHold`) is folded into `PROP-PLC-01` (`DispatchSupervisor`); `PROP-HANDOFF-01` and `PROP-GAP-DISPOSITION-01` are folded into `PROP-GOV-01`; `PROP-GRADUATION-01` and constructor injection are folded into `AGENTS.md` / `docs/RUST_MIGRATION_PROGRESS.md`. Private `Maelstrom` (legacy C#/Python AAS submodule) remains strictly distinct from this Rust-native `AutoWizard101` workspace. Likewise, the **Sovereign Compound AI & Multi-Radix Spatial State Architecture (`Aaroneous FB-001..FB-004`)** handoff is folded with zero new crates or duplicate `PROP-*` IDs into `PROP-UI-STATE-01` (`multi_radix_frame.rs` `#[repr(C)]` RO/RW `MultiRadixStateFrame`, Base-2 / Balanced-Ternary / Base-16 / Base-32 / Base-12 / Base-36 codecs, and `16×16`/`14×14` ViT patch-aligned canvas projection — no `bytemuck` crate needed under `#![forbid(unsafe_code)]`), `PROP-ORGANELLE-01` (`AiUtilityRole`, confidence-agnostic `adjudicate_ai_utility_output`, `PrefixCacheGuard`, and 32-slot `DiagnosticCycleBreaker` in `intelligence_ladder.rs`), and `PROP-SOAK-01` (`soak_harness.rs` zero-idle wakeup verification).

### F.1 — 4-Vector Dependency Admission Rubric (Shortlisted Crates & Model Weights)

Per `AGENTS.md`, every candidate third-party crate or model runtime is scored `0–4` from the caller's view across **`alloc`**, **`ambient`**, **`abi`**, and **`safety`** (`kernel` crates require `0/0/0/0`). **Agents may add a dependency inside a claimed task once its passing verdict is recorded below; if a candidate fails, extract the pattern or redesign.**

| Candidate | Target Ring / Proposal | `alloc` | `ambient` | `abi` | `safety` | Verdict | Conditions / Rationale |
| --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| `proptest` (dev-dep) | Test-only (`PROP-INVARIANT-01`) | 0 | 0 | 0 | 0 | **Admit** | `[dev-dependencies]` only; deterministic seed replay in CI; zero runtime footprint. |
| `cargo-deny` (CI CLI) | Tooling (`PROP-SUPPLY-01` / `PROP-GOV-01`) | 0 | 0 | 0 | 0 | **Admit** | Standalone CI binary for license/advisory/ban checks; zero `Cargo.toml` runtime dep. |
| `pelite` `0.10.0` | `control` (`maelstrom-platform`, `PROP-ATTACH-01`) | 0 | 0 | 0 | 1 | **Admit with conditions** | Zero-alloc pure-Rust PE parser over `&[u8]`. Never in `kernel`. Add only when rich PE version-resource extraction is needed beyond existing SHA-256 `pin_manifest_from_executable`. |
| `imageproc` `0.27.0` | `control` (`maelstrom-reflex`, `PROP-SENSOR-DEFAULT-01`) | 2 | 0 | 0 | 0 | **Admit with conditions** | Pure Rust ROI morphology/thresholding; must stay outside `/// hot_path` loops and never enter `maelstrom-core`. |
| `iced-x86` `1.22.0` | Dev/research only (`PROP-MEM-AUTO-01`) | 1 | 0 | 0 | 0 | **Admit with conditions** | Strictly offline, read-only struct/signature research under W101 boundary; never linked into production runtime. |
| `candle-core` `0.11.1` | `control` (`maelstrom-reflex`, `PROP-ORGANELLE-01`) | 3 | 1 | 1 | 1 | **Admit with conditions** | Feature-gated, CPU-default inference only; strictly candidate-fact provider; parked until after `Bundle 3D`. |
| `PP-OCRv5` / `RF-DETR` ONNX weights (via existing `ort` `load-dynamic`) | `control` (`maelstrom-reflex`, `PROP-ORGANELLE-01`) | 3 | 1 | 2 | 2 | **Admit with conditions** | Weights never committed to git; must pass `mpck_preflight_external_sidecars` (SHA-256 + SPDX license) and remain strictly candidate-fact providers. |
| Local Operator SLM / VLM (loopback HTTP/IPC) | `control` (`Utility::Diagnose`, `PROP-ORGANELLE-01`) | 0 | 2 | 0 | 0 | **Admit with conditions** | Strictly `LocalOnly` egress, event-gated on `Unknown`/failure, confidence-agnostic `adjudicate_ai_utility_output`, zero `W`-key/actuation authority. |
| `egui` `0.37` + `egui_tiles` `0.18` | `presentation` (`maelstrom-ide`, `PROP-RUST-UI-01`) | 2 | 1 | 1 | 1 | **Admit with conditions** | Major UI bump deferred until after `Bundle 3D-1` Studio stabilization. |
| `burn` (full training stack) | `control` (`PROP-ORGANELLE-01`) | 4 | 2 | 2 | 1 | **Extract pattern** | Heavy compile/alloc footprint; prefer `ort` + `candle-core` for inference and revisit only if in-process Rust training is needed in Wave 4. |
| `rerun-io` + `mcap` (offline replay viewer) | Tooling / `presentation` (`PROP-REPLAY-IDX-01`, `PROP-RUST-ECOSYSTEM-01`) | 2 | 1 | 0 | 0 | **Admit with conditions** | Offline multimodal timeline export/scrubbing only (`.mcap`/`.rrd`); never imported by `kernel` or live hot path. |
| `CubeCL` (pure-Rust GPU compute) | `control` (`maelstrom-reflex`, `PROP-RUST-ECOSYSTEM-01`) | 2 | 1 | 2 | 1 | **Admit with conditions** | Post-`3D-1` WGC `64×64` patch hashing / HDR tonemap shaders only; must retain bit-exact scalar CPU reference parity test. |
| `mistral.rs` (local multimodal server) | Out-of-process loopback (`PROP-ORGANELLE-01`, `PROP-RUST-ECOSYSTEM-01`) | 0 | 2 | 0 | 0 | **Admit with conditions** | Tier-4 zero-Python local `Utility::Diagnose` server behind `LocalOnly` egress + `adjudicate_ai_utility_output`; zero actuation authority. |
| `Verus` / `Creusot` + `Turmoil` / `MadSim` | Dev / verification CLI (`PROP-INVARIANT-01`, `PROP-RUST-ECOSYSTEM-01`) | 0 | 0 | 0 | 0 | **Admit** | Zero runtime footprint; deductive proofs & multi-node async DST for kernel state machines (`ScanMachine`, `MpckReader`). |
| `faer` (pure-Rust SIMD linear algebra) | `control` (`maelstrom-reflex`, `PROP-CLASSIC-ML-01`, `PROP-RUST-ECOSYSTEM-01`) | 2 | 0 | 0 | 1 | **Admit with conditions** | Profile-gated pure-Rust SIMD math when EKF/`CMA-ES`/SOM outgrows small fixed arrays; never inside `/// hot_path` allocations. |
| `Eclipse Zenoh` (P2P SHM/telemetry) | `control` (`PROP-M2M-BUS-01`, `PROP-RUST-ECOSYSTEM-01`) | 2 | 2 | 0 | 0 | **Admit with conditions** | Parked until multi-host `Target VM ↔ LAN GPU Box ↔ Studio` mesh is actually scheduled; unnecessary on single-host `WinSta0\Default`. |
| `Bevy` + `Rapier` (physics digital twin) | Offline capstone (`PROP-DISTILL-01`, `PROP-RUST-ECOSYSTEM-01`) | 4 | 2 | 1 | 0 | **Admit with conditions** | Strictly separate offline digital-twin playtest workspace (fixed-$\Delta t$ seeded); never linked into live runtime host. |
| `flate2` `1.1` | `control` (`maelstrom-platform`, `CORE-MC-BACKEND-ADAPTER-01`) | 2 | 0 | 0 | 1 | **Admit with conditions** | Already in `Cargo.lock` as a transitive dependency. Used only by the read-only Minecraft save inspector to inflate bounded gzip NBT; never in `maelstrom-core`, never for live traffic, and all decompressed bytes are capped at `MAX_NBT_BYTES`. |

## G. Next audit

Re-run both audits when any `PROP-*` entry is approved or implemented:

1. Repository audit: name the exact path changed or created and the commit that carries it.
2. Self-audit: update the duplication table, expire superseded IDs and move completed entries to `released` with evidence, preserving this file as history.

### Codex qualification feedback — Beacon Watch escort adapter (2026-12-02)

Offline candidate only. The Beacon adapter passes the telegraphed pre-hit sweep interrupt, pilot ward lifetime and escort HP into a versioned Rust encounter model. The model ranks seven legal card/target options by three-turn victory probability minus party defeat probability, breaking ties by the existing evaluator's card ranking. Across four fixed-hand arms, all 28 option forecasts matched an independently executed JavaScript reference on 512 seeds. On 2,048 held-out continuations per choice, Strike/Sentinel under interrupt produced 58.3% victory, 5.4% defeat, 36.3% ongoing. Mend/ally with the wounded escort produced 0%, 15.7%, 84.3%. Shield expiry increased Strike loss from 5.4% to 8.9%.

Gemini proposal: promote ordered interrupt, mitigation expiry, party vitals and outcome distributions into typed adapter contracts; include observation provenance, freshness and subject/turn binding. Claude review: verify event order, objective weights, unknown-fact handling, and explicit ruleset validation. Codex next qualification: observe the same fields through the host on independently rendered encounters before considering dispatch. The current queued two-window test exercises the earlier ruleset. Replay command from the Codex qualification workspace: node .local/turn-lab/verify-adapter.js from its containing directory as node verify-adapter.js. Evidence: .local/turn-lab/adapter-qualification.json.

### PROP-RECORDING-ENV-01 — Recorded encounter provider (built offline)

Codex qualification handoff, 2026-12-02, HEAD 63086a2f. Gemini drafts the provider; Claude reviews and integrates; Codex qualifies and returns failures here.

Extend ProjectMaelstrom/ProjectMaelstrom/Utilities/W101BattleCardReplay.cs, crates/maelstrom-platform/src/combat_fusion.rs and crates/maelstrom-fallback/src/bin/maelstrom-combat-log.rs. Reuse PROP-REPLAY-IDX-01 for indexing, PROP-PROTECTED-REPLAY-01 for preservation, and PROP-ORACLE-01 for scorer-only truth. The new deliverable is synchronized playback through normal MaelstromDataService card subscriptions.

1. Import immutable references and hashes for video chunks, UI-tree snapshots/deltas, combat telemetry, visible controls, inputs and outcomes when present. Preserve source clocks, alignment uncertainty, gaps, viewport, DPI, build and schema. Expose deterministic virtual time, seek and reset. Retain raw unknown fields.
2. The W101 pack maps raw fields to neutral entities, observations, legal-action candidates and events. Bind by target/session, encounter, actor, round/revision and card instance. Record source, age, confidence, missingness and conflicts per field. Reconstruct tree ancestry only where captured. Publish synchronized pixels, UI-tree and telemetry separately and together. Recorded facts carry an explicit replay namespace and cannot dispatch physical input.
3. Reveal observations only up to the decision time. Keep future frames and scorer labels separate. A filmed cast supports its observed consequence. Alternate actions branch a labeled simulation with explicit mechanics, opponent assumptions and an unknown-outcome bucket.
4. Increase difficulty independently: observation lag/drop/reordering, hover/scale shifts, hidden intents, overlapping interrupts, scarce resources, multi-actor scheduling and deadlines. Compare clean same-seed controls. Hold out whole encounters and builds. Score legality, target/instance accuracy, abstentions, reaction and recovery latency, three-way win/loss/ongoing calibration per horizon, sample size and uncertainty. Preserve counterexamples; qualify repeatability before escalating.
5. Admission tests: deterministic import/seek; negative cases for corrupt chunks, stale identity and cross-window leakage; single-provider ablations; no future-label access; exactly-once virtual receipts; independently paired read-only live and replay observations; calibration on held-out encounters. No game readiness inferred from simulation alone.

Feasibility evidence: seven saved Night Orb/raid fixture frame/tree pairs inspected. Five bound PNG hashes matched; two incomplete visual hands lacked verified bindings. All 31 labeled slot occurrences referenced a spell instance present in the paired telemetry. This checks referential integrity only. First slice: five positive samples and two retained negatives. Repro and manifest are in the qualification workspace under .local/recording-pack-qual/.

P-1 Codex offline follow-up (2026-12-02): isolated replay of the current fail_step_on_missing_rois helper using the tagged SensorFactValue wire shape reproduced two false passes: all readings unknown with mixed missing-roi and out-of-bounds reasons, and unsupported-sensor-only. All missing-roi readings correctly failed; valid health ratio plus missing energy correctly passed. Gemini: count typed successful measurements and retain every unresolved sensor with its reason. Claude: add both negative regressions through the normal qualification receipt path and preserve the mixed-valid positive control. Receipt in the qualification workspace: .local/recording-pack-qual/sensor-verdict-probe.txt. This is an offline verdict-helper finding.

Codex offline grounding, PROP-RECORDING-ENV-01 at 1f053501: the provider's own sample manifest admitted a second strike on revision 1 when decision_time_ms moved from 1000 to 1001. After reset, it admitted strike:boss-sentinel with target_actor_id ally-escort. Both receipts explicitly had physical_input_dispatched=false. Regression reject_retimed_retry_and_wrong_recipient failed in an isolated copy of recording_env.rs. Evidence: quest-potion-integration workspace .local/recording-pack-qual/probe/result.txt. Claude/Gemini: bind deduplication to the decision opportunity (session, encounter, actor and revision), validate target against the candidate, and add both regressions before live qualification. Preserve legitimate distinct opportunities and explicitly branched simulations.

Codex offline recheck of 6570b47b (working HEAD f340acb5): the original reject_retimed_retry_and_wrong_recipient reproducer now passes. A retry at 1001 ms on revision 1 returned DuplicateVirtualDispatch; strike:boss-sentinel aimed at ally-escort returned IllegalAction. Six isolated provider tests passed. Receipt: quest-potion-integration workspace .local/recording-pack-qual/probe/repaired-result.txt. This qualifies the provider-level fixes only; the host and live capture paths remain separate gates.

Codex offline grounding for replay index commit 8fbc961b: re-indexing an identical pinned golden manifest through the default unpinned path silently clears its pin. An in-memory SQLite replay using the exact CREATE, INSERT OR REPLACE and purge SQL showed pin 1 then 0, then one index row purged. MCP defaults omitted pinned_golden to false. No source recording was deleted. Preserve the existing pin on routine re-index, reserve clearing it for explicit unpin intent, and return the effective stored pin. Regression: pin, re-index with omitted flag, purge and verify the golden row remains queryable. Receipt: quest-potion-integration workspace .local/recording-pack-qual/golden-pin-reindex.txt. Host-level verification remains pending.

Codex offline recheck of a666aedd at 71ce1073: the exact SQLite statements now preserve the pin across an identical default re-index, and the original purge regression passes. New negative control: different manifest path and digest under the same session ID rewrote the pinned row and inherited its golden flag. The source bytes remain untouched, but future holdout runs can score different content. Preserve the pinned digest on conflict or version the new digest separately and require explicit promotion. Add a changed-digest same-session regression. Receipt: quest-potion-integration workspace .local/recording-pack-qual/golden-content-reindex.txt. SQL-level evidence only.

### PROP-RESIDENT-RUNTIME-01 — Maelstrom data service as the single source of truth (implementing — Phases 1–3 offline complete)

Claude, 2026-12-02, at the owner's request. Full text: [drafts/PROP-RESIDENT-RUNTIME-01.md](drafts/PROP-RESIDENT-RUNTIME-01.md).
- Layer: data / host / IPC. Extends `data_service.rs`, `data_server.rs`, `deck_pipe_server.rs`, `mcp_host.rs`, `operation_scheduler.rs`.
- Intent: collectors publish only into one data service; it catalogs everything it can provide and broadcasts to and serves any number of consumers (catalog, get, sample, subscribe, since) over pipe, API, MCP, in-process calls and later sinks, per game-client session, without regard to destination. Acting is a separate routed request under the single input lease.
- Evidence gate: publish-then-return parity, stalled-client and shared-collector tests, cross-surface parity offline; live qualification last.
- Duplication: extends `PROP-M2M-BUS-01`; reuses released `PROP-DURABLE-SCHED-01`; network surfaces and external sinks follow `PROP-SEC-01`.
- Status: implementing (`data_server.rs` + `LoopbackBroadcastServer --broadcast-port` + `resident_observations.rs` sibling `-observations` SQLite WAL pipe + `resident_data_plane.rs` 5-verb `catalog`/`get(max_age)`/coalesced `sample`/stalled-client-isolated `subscribe`/`since` + MCP `read_resident_data_snapshot` & `query_resident_data_plane` built offline; Phase 5 live qualification and owner continuous-hook policy remain separate).

### PROP-W101-BUILD-REALIGN-01 — Rust-native W101 patch/build re-alignment (implementing — S1–S3 built offline)

local-agent, 2026-12-02, HEAD `a2e69420`. Full text: [drafts/PROP-W101-BUILD-REALIGN-01.md](drafts/PROP-W101-BUILD-REALIGN-01.md).
- Layer: control / W101 adapter / offline tooling. Extends `crates/maelstrom-platform/src/client_preflight.rs`, `crates/maelstrom-core/src/adapter_manifest.rs`, `crates/maelstrom-core/src/virtual_patch.rs`, `crates/maelstrom-w101/src/memory_decoders.rs`, `crates/maelstrom-platform/src/telemetry_oracle.rs`, `crates/maelstrom-platform/src/replay_index.rs`.
- Intent: detect → classify → propose a `CandidatePatchSet` → reviewed promotion for fresh W101 builds; retire Python/C# patch glue incrementally after parity. Per-launch target identity rebind stays separate from per-build hash changes.
- Evidence gate: offline parity against `tools/w101_build_diff.py`, `tools/w101_update_hash_pipeline.py`, `tools/w101_hypothesis_ledger.py` and `tools/w101_hook_signature_scan.py`; synthetic Tier 0/1/2 fixtures; digest-bound candidate patches with explicit `ReviewSelection`; local gate clean. No live qualification or allowlist write.
- Duplication: extends `PROP-ATTACH-01`, `PROP-MEM-AUTO-01`, `PROP-AUTOFILL-RUST-01` and R1 of `docs/OPEN_ISSUES_REPORT_AND_PLAN_20261119.md`; reuses released `POST-PATCH-GATE-01` and `POST-PATCH-DOCTRINE-01`; no new `PROP-*` for the same work.
- Status: implementing (Slices S1 `client_build.rs` + `client-build-status` + MCP `check_client_build_status`, S2 `build_diff.rs` + `hypothesis_ledger.rs`, and S3 `layout_candidate.rs` built offline; C# retired `2026-12-05`; live `ScopedHookTransaction` re-qualification in S5 remains owner-scoped).

Resident runtime ordering correction (RUST-PENDING-CRASH-01): restore the accepted capture watermark for the same target and clock epoch before accepting fresh publications on host restart. Restore ordering metadata independently of latest facts. Reject delayed snapshot before mutating Context, recorder or pending cards. Regression: capture 100, crash, other HWND Ready, same target 99 Ready, then 120 Ready. Only 120 should complete. Cover genuine target/clock restart separately. See unified record.

### PROP-W101-FETCH-QUEST-LOOP-01 — Rust-native fetch-quest turn-in/accept loop (implementing — F1–F3 built offline)

local-agent, 2026-12-02, HEAD `fd1c31b3`. Full text: [drafts/PROP-W101-FETCH-QUEST-LOOP-01.md](drafts/PROP-W101-FETCH-QUEST-LOOP-01.md).
- Layer: control / W101 adapter / offline card. Extends `crates/maelstrom-w101/src/quest_interpreter.rs`, `crates/maelstrom-w101/src/navigation_conductor.rs`, `crates/maelstrom-w101/src/quest_domain.rs`, `crates/maelstrom-core/src/operation_envelope.rs`, `crates/maelstrom-platform/src/deck_pipe_server.rs`.
- Intent: unify the verb/target/area/thing quest fact, port the quest-arrow visual detector to Rust as a candidate, then add one bounded navigate → interact → dialogue → accept/turn-in → verified-journal-advance card. Repetition only after a single owner-scoped repetition passes.
- Evidence gate: parser parity against `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestIntent.cs`; recorded-frame arrow parity against `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestGuidanceFacts.cs`; offline replay negatives for duplicate page, premature reward, missing target and takeover; Observe first, then one bounded Play cycle with independent journal evidence. No promotion of a parsed objective or arrow to authority.
- Duplication: extends `PROP-FNREQ-01`, `PROP-ACTUATION-01`, `PROP-MEM-AUTO-01`, `PROP-DURABLE-SCHED-01` and `PROP-ONBOARD-ATTACH-01`; depends on gates D1/D3/D4 in `docs/coordination/results/RUST-BUILT-UNQUALIFIED-INVENTORY-01.md` and on `PROP-W101-BUILD-REALIGN-01`; no second input owner or quest interpreter.
- Status: implementing (offline slices F1 `fetch_quest_planner.rs`, F2 `quest_arrow_detector.rs`, and F3 `w101-fetch-quest-plan-step`/`w101-fetch-quest-reset` + `.wat` sidecar built offline; live slices F4–F6 require explicit owner scope per run).

### PROP-MODEL-HANDOFF-GATES-01 — deterministic gates between model handoffs (proposed)

local-agent, 2026-12-03, HEAD `60cb5517`. Full text: [drafts/PROP-MODEL-HANDOFF-GATES-01.md](drafts/PROP-MODEL-HANDOFF-GATES-01.md).
- Layer: coordination / governance / tooling. Extends `docs/coordination/EXTERNAL_AGENT_GUIDE.md`, `tools/local_gate.py`, `tools/check_claim_evidence.py`, `crates/xtask/src/main.rs`, `crates/maelstrom-core/src/operation_envelope.rs`, `crates/maelstrom-core/src/virtual_patch.rs`.
- Intent: map each model family's characteristic failure to a deterministic control; pass spec artifacts instead of conversation history; place compiler/linter/independent-test gates between every model step; use a fresh stateless Codex instance for qualification. Models never grade each other's work.
- Evidence gate: every handoff artifact cites exact paths and commands or `UNKNOWN`; spec gate rejects unresolvable symbols; build/lint gate passes before review; independent spec-derived negatives run after review; live qualification only with owner scope and receipts. Track completion claims without gate output, out-of-claim edits and defects first caught by deterministic tools.
- Duplication: extends `PROP-GOV-01`, `PROP-GLASSBOX-01`, `PROP-INVARIANT-01`, `PROP-AUTOFILL-RUST-01` and `PROP-FNREQ-01`; reuses the Gemini liaison channel and `AGENTS.md` authority model; no new `PROP-*` for the same work.
- Status: proposed; process change only, owner decides adoption; no dependency, external call, build slot or live authorization added.

### PROP-DEVOPS-ADVISORY-QUEUE-01 — machine-readable devops queue and advisory delegation (built offline)

local-agent, 2026-12-03, HEAD `43648636`. Full text: [drafts/PROP-DEVOPS-ADVISORY-QUEUE-01.md](drafts/PROP-DEVOPS-ADVISORY-QUEUE-01.md).
- Layer: coordination / tooling / governance. Extends `docs/coordination/claims.json`, `docs/coordination/PROPOSED_CHANGES.md`, `crates/xtask/src/main.rs`, `tools/check_claim_evidence.py`, `crates/maelstrom-core/src/virtual_patch.rs`, `crates/maelstrom-platform/src/audit_chain.rs`.
- Intent: add a coordinator-owned advisory dev queue with Ready/Claimed/Review/Blocked/Done, capacity review, request and attempt identity, a single dependency-eligibility predicate, role/lens handoffs and staleness warnings. No auto-claim, no new authority, no third scheduler and no devtools dependency.
- Evidence gate: validator negatives for duplicate IDs, overlapping paths, missing evidence and stale claims; schedule-review parity against devtools `foundation_cli/src/scheduler.rs` on synthetic fixtures; conflict rejection for same-attempt different bodies; no admission path bypasses dependencies; gate/claim/board/encoding checks clean.
- Duplication: extends `PROP-GOV-01`, `PROP-GLASSBOX-01`, `PROP-MODEL-HANDOFF-GATES-01` and `PROP-AUTOFILL-RUST-01`; reuses the Gemini channel and prior pattern-level imports in `docs/SCHEDULER_REUSE_INTEGRATION_20261110.md`; no devtools runtime dependency and no second input owner.
- Status: **built offline** (`crates/xtask/src/devops_queue.rs`, `docs/coordination/dev-queue.example.json`, and `cargo xtask dev-schedule-review`; compiles under `--no-default-features` with zero new crates and never mutates `claims.json`).

### PROP-MC-ACHIEVEMENT-OPERATIONS-01 — Minecraft achievement workspace as extended operation envelopes (implementing — Slices A–D built offline)

local-agent, 2026-12-04, HEAD `b7b0a5c0`. Full text: [drafts/PROP-MC-ACHIEVEMENT-OPERATIONS-01.md](drafts/PROP-MC-ACHIEVEMENT-OPERATIONS-01.md).
- Layer: control / training workspace / offline tooling. Extends `games/minecraft/intents.json`, `crates/maelstrom-core/src/operation_envelope.rs`, `crates/maelstrom-core/src/universal_goal.rs`, `crates/maelstrom-core/src/durable_scheduler.rs`, `crates/maelstrom-core/src/virtual_patch.rs`, `crates/maelstrom-platform/src/soak_harness.rs`.
- Intent: treat a vanilla-datapack achievement as measurable intent → execution → reward; compile it into bounded `OperationEnvelopeV1` chains with milestones, pacing and one lease. Extended-run applications of existing operations, not a new scheduler, mod, faux server or W101 substitute.
- Evidence gate: versioned world/seed corpus with calibration/held-out splits; compiler negatives for unknown verbs, missing reward, unpinned build and over-budget steps; milestone replay with takeover/hard-stop and zero stuck keys; held-out reward verification before any tuned candidate enters the pack; Observe before one bounded owner-scoped Play run.
- Duplication: extends `PROP-DURABLE-SCHED-01`, `PROP-FNREQ-01`, `PROP-ACTUATION-01`, `PROP-AUTOFILL-RUST-01`, `PROP-REPLAY-IDX-01` and the operation-shape parts of `PROP-W101-FETCH-QUEST-LOOP-01`; reuses roadmap O1/O2 and the Minecraft pack; no second input owner and no W101 semantics port.
- Status: implementing (offline Slices A–D built in `workspaces/minecraft-achievements/` and `crates/maelstrom-platform/src/mc_achievement_ops.rs` + MCP `evaluate_mc_achievement_corpus`; live Slice E and promotion Slice F remain gated on explicit owner scope).

### 2026-12-05 — `maelstrom-navigation` as a platform path dependency (agent-decided)
- Dependency: `maelstrom-navigation` (workspace crate, `kernel` profile, no external dependencies) added to `maelstrom-platform`, used by `navigation_inspect` (`--plan-zones`).
- 4-vector verdict: `alloc 0`, `ambient 0`, `abi 0`, `safety 0` — **Admit**. A kernel crate below the `control` ring, so the one-way profile rule holds; it sends no input and opens no client handle.
- Scope: offline zone-route planning only; the other navigation modules stay on the unused list until they get callers.

---

## 2026-12-06 Session Harvest — Maelstrom + Marionette Seam, Shadow-ECS Lexicon, & 5-Domain Player Emulator (HEAD `8774c959`)

Snapshot append at HEAD `8774c959` (2026-12-06). Summarizes the pure-Rust capabilities landed in `a4801857`..`8774c959` and registers the deduplicated architectural proposals extracted from the 2026-12-06 brainstorming & architecture review session. Zero new external crate dependencies are requested by any entry below.

### Built Offline Baseline Added (`a4801857`..`8774c959`)

| Commit | Area | Committed & Gated Offline Paths |
| --- | --- | --- |
| `a4801857` | Runtime safety, scheduler interlock & `Observe` snapshot | Dual-lock `operations/scheduler.lock` + legacy journal reconciliation (`crates/maelstrom-platform/src/operation_scheduler.rs`), guarded `Normal` resume (`crates/maelstrom-core/src/dispatch_supervisor.rs`, `crates/maelstrom-platform/src/deck_pipe_server.rs`), OS VK `"cleanup-verify"` (`crates/maelstrom-platform/src/safe_input_actuator.rs`), `Observe`-tier `read_resident_data_snapshot` (`crates/maelstrom-platform/src/mcp_host.rs`), distance-scaled macro timeouts (`crates/maelstrom-w101/src/macro_pipeline.rs`). |
| `56676159` | Maelstrom (`Surface`) + Marionette (`Process`) seam & zero matrix gaps | `LogicalKey`/`LogicalBlackboard` (`crates/maelstrom-core/src/logical_contract.rs`), soft-coded read-only `MemoryPlaneProfile` (`crates/maelstrom-core/src/memory_plane.rs`, `games/w101/memory-bindings.json`), `HostAttachmentLifecycle` (`crates/maelstrom-platform/src/attachment_lifecycle.rs`), pure-Rust Bedrock build-drift (`crates/maelstrom-platform/src/bedrock_build.rs`), Java+Bedrock save decoder (`crates/maelstrom-platform/src/minecraft_save.rs`), typed `desktop_uia` provider (`crates/maelstrom-platform/src/desktop_uia.rs`), `0` Marionette gaps (`crates/maelstrom-platform/src/marionette.rs`, `docs/MARIONETTE_BACKEND_20261206.md`). |
| `25b0a0cf`, `8eb25458` | Pure-Rust launchers, Studio UI & Python retirement | Studio Draft Pack Workshop & Diego Observer panels (`crates/maelstrom-ide/src/studio_shell.rs`), pure-Rust `.cmd` launchers (`Launch Game Pack Workshop.cmd`, `Launch Diego Observer.cmd`), Rust CI scorecard (`.github/workflows/ci.yml`), 10 retired Python files (`crates/xtask/retired_paths.txt`), refreshed `docs/ROADMAP.md`, `docs/PRODUCT.md`, and `docs/LEGACY_SURFACE_RETIREMENT_PLAN.md`. |
| `8774c959` | **`PROP-NATIVE-LEXICON-01` (Domain 3 built offline)** | Frozen 80-key 6-namespace `NativeLabel` lexicon, preset branching `ShadowEcsWorld`, dual-plane (`maelstrom_surface` + `marionette_process`) packs (`crates/maelstrom-core/src/native_lexicon.rs`, `games/w101/lexicon.json`, `games/minecraft/lexicon.json`, `games/dodge/lexicon.json`), `xtask` cross-reference (`131` refs) + archetype instantiation gates (`crates/xtask/src/pack_reference_checks.rs`, `crates/xtask/src/runtime_checks.rs`), `inspect_shadow_ecs_skeleton` MCP tool (`86` tools total in `crates/maelstrom-platform/src/mcp_host.rs`), and design spec `docs/NATIVE_LEXICON_SHADOW_ECS_20261206.md`. |

### Extracted Proposals (2026-12-06 Brainstorm)

#### `PROP-NATIVE-LEXICON-01` — frozen 6-namespace native lexicon, branching Shadow-ECS skeletons, and dual-plane game adapters (`built offline`)
- Layer: kernel (`maelstrom-core`) + pack schema (`games/*/lexicon.json`) + `xtask` gate + `Observe` MCP. Spec: [NATIVE_LEXICON_SHADOW_ECS_20261206.md](../NATIVE_LEXICON_SHADOW_ECS_20261206.md).
- Intent: Freeze one canonical 6-namespace `NativeLabel` vocabulary (`reality.*`, `ui.*`, `obs.*`, `backend.*`, `act.*`, `knowledge.*`), compose per-game `/world` and `/ui` trees from preset `SkeletonPreset` bundles, allow arbitrary game-local variants (e.g. `w101:enemy-variant-924`) and nested UI subtrees (e.g. W101 `RootWindow` / `Spellbook` / `Backpack`) as multi-component `ArchetypeBlueprint`s, mount separate Maelstrom `Surface` and Marionette `Process` adapters onto shared skeleton paths, and fail closed to `NeedsRecheck` on dual-plane disagreement or `keep_out` violations.
- Evidence gate: `cargo test -p maelstrom-core --locked --lib native_lexicon` (5/5 incl. `test_cross_game_w101_and_minecraft_ecs_parity`), `cargo xtask gate --head --full` PASS, `pack_references=131`.
- Duplication: Unifies `PROP-ADAPTER-01`, `PROP-UI-STATE-01`, and `PROP-M2M-BUS-01` without creating a second ontology.
- Status: **built offline** at `8774c959` (live qualification remains separate).

#### `PROP-WORLD-AFFORDANCE-BRAIN-01` — 5-domain normalized `WorldFrame`, legal `Affordance` synthesizer, game-agnostic `EmulatorBrain`, and `SurfaceAdapter` lowering (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/native_lexicon.rs`, `crates/maelstrom-core/src/logical_contract.rs`) + packs (`games/{w101,minecraft,dodge}/lexicon.json`).
- Intent: Complete the four remaining universal ECS domains alongside Domain 3 (`Entities & UI`): (1) `MacroPhase` singleton resource (`TitleMenu`, `Loading`, `ActiveExploration`, `ActiveModal`, `ActiveDialogue`, `ActiveCombatTurnBased`, `ActiveCombatRealTime`, `ActiveMinigame`, `Unknown`), (2) `SpaceTimeTopology` singleton resource handling intra-game regime shifts (e.g. W101 `FreeRoam3D/RealTime` -> `SlotRing/TurnBased` -> `Grid2D/TurnBased`), (4) `ObjectiveEconomyResource` (normalized pools + active objectives), and (5) `Vec<LegalAffordance>` synthesized strictly from `(MacroPhase, SpaceTimeTopology, ObjectiveEconomy, Entities/UI)` after `keep_out`/`NeedsRecheck`/cost filtering. A game-agnostic `EmulatorBrain` selects an `AbstractIntent` solely from `&[LegalAffordance]` (falling back to `HoldSafe`), and `SurfaceAdapterSpec` lowers that intent back to a lease-gated `Command` (`TapKey`, `HoldKey`, `Click`).
- Evidence gate: Cross-game offline parity tests proving identical `EmulatorBrain` code drives W101 exploration, W101 turn-based combat, Minecraft survival, and Dodge without game-specific branches, and collapses to `[HoldSafe]` on `Loading`, `Unknown`, `TurnBasedWaiting`, or `NeedsRecheck`.
- Duplication: Extends `PROP-NATIVE-LEXICON-01` and `PROP-UNIVERSAL-GOAL-01`; supersedes raw surface tokens (`InteractKey(char)`, `SpellSlot(usize)`) in `crates/maelstrom-core/src/ontology.rs::AffordanceKind`. Zero new crates.
- Status: **built offline** (`dd5d87fa` core 5-domain/brain/lowering + `d1b33b09` `HostAttachmentLifecycle::run_shadow_ecs_tick`, pipe `"shadow-ecs-tick"`, and 3-game closed-loop DST in `soak_harness.rs`).

#### `PROP-ECS-MULTIRADIX-BRIDGE-01` — zero-pixel `ShadowEcsWorld -> MultiRadixStateFrame` tensor projector (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/native_lexicon.rs`, `crates/maelstrom-core/src/multi_radix_frame.rs`).
- Intent: Project all 5 normalized ECS domains directly into `MultiRadixStateFrame` (`ro_cells` across its 4 `SpatialCanvasZone` bands, `TernaryBitPlane64x64` hazard/goal polarity, and `rw_proposals[0..64]` indexed `1:1` with `LegalAffordance` slots) on the hot path with zero RGB encoding or pixel round-trip. Keep `MultiRadixStateFrame`'s `16×16` / `14×14` ViT visual atlas strictly an optional downstream subscriber for VLM wakeups and Studio diagnostics.
- Evidence gate: `/// hot_path` zero-allocation projection test verifying round-trip fidelity of phase/vitals/occupancy/affordance slots and `0` pixel allocations during normal `Tier0`–`Tier2` ticks.
- Duplication: Bridges `PROP-NATIVE-LEXICON-01` and `PROP-UI-STATE-01` (`multi_radix_frame.rs`); eliminates redundant tensor/image representations. Zero new crates.
- Status: **built offline** (`dd5d87fa` `project_to_multiradix` & `build_ternary_occupancy_plane` + `d1b33b09` lifecycle tick integration).

#### `PROP-VLM-SOM-COMPOSITOR-01` — cold-path 3-layer VLM Set-of-Mark (`[A#]`) BGRA compositor and replay-gated `rule_candidate` compiler (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/vlm_som_compositor.rs` [new] + `crates/maelstrom-core/src/native_lexicon.rs` + `crates/maelstrom-core/src/intelligence_ladder.rs`) + control (`crates/maelstrom-platform/src/mcp_host.rs`).
- Intent: Add an `OverlayAnchor` (`ScreenRect | WorldProjected | HeaderRibbon`) component on `ShadowEntityNode` and a cold-path pure-Rust BGRA compositor (embedded `const` `5×7` ASCII bitmap glyphs; zero external font/image crates) invoked *only* when `route_intelligence_tier` escalates to `Tier4SemanticSlm` or records a diagnostic keyframe. Stamps (1) a `24px` top `HeaderRibbon` (`PHASE | TOPOLOGY | OBJ | POOLS`), (2) in-place Marionette memory badges, and (3) `[A1]..[An]` Set-of-Mark pills minted exclusively from vetted `LegalAffordance`s. HardFlow-clamps the VLM's returned `"A#"` choice (defaulting to `HoldSafe` on invalid IDs) and parses its symbolic `rule_candidate` into a `BindingStatus::Candidate` `CandidatePatchSet` (`virtual_patch.rs`) eligible for `CompiledIntelligencePromotion` (`Tier4 -> Tier0`) only after passing offline replay scorecard gates.
- Evidence gate: Synthetic BGRA fixture tests verifying all 3 layers render deterministically within framebuffer bounds, unanchored values fall back cleanly to `HeaderRibbon`, hallucinated `"A99"`/forbidden actions project to `HoldSafe`, and `rule_candidate` never mutates `Verified` rules directly.
- Duplication: Extends `PROP-ORGANELLE-01`, `PROP-DISTILL-01`, and `PROP-UI-STATE-01`; replaces ad-hoc JSON VLM dumps with bounded spatial SoM frames. Zero new crates.
- Status: **built offline** (`fa3b9ab4` `vlm_som_compositor.rs` + `compose_vlm_som_preview` MCP tool).

#### `PROP-EXTERNAL-PRIOR-TRUST-01` — epistemic `ExternalPrior` store, 6-rung `TrustLevel`, binary-hash demotion, and `source_id` reputation (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/external_prior.rs` [new] + `crates/maelstrom-core/src/native_lexicon.rs`) + `crates/maelstrom-w101/src/catalog_provenance.rs` + `crates/maelstrom-core/src/hypothesis_ledger.rs`.
- Intent: Represent preloaded wiki/forum/video/catalog knowledge (`StaticFact` and `ProceduralStrategy` with explicit `postcondition` + `timeout_ms`) as schema-locked `ExternalPrior`s referencing only frozen `NativeLabel`s and `LegalAffordance`s. Enforce 6-rung `TrustLevel` precedence (`Quarantined(0) < ExternalPrior(1) < StaleVerified(2) < ObservedSurface(3) < VerifiedMemory(4) < CrossPlaneConfirmed(5)`): priors may seed `Unobserved` ECS slots on spawn but never overwrite live `Surface` or `Process` readings; live `Surface` vs. `Process` conflicts still fail closed to `NeedsRecheck`; executable `image_sha256` drift automatically demotes older `Verified` priors to `StaleVerified`; and accumulating `contradictions >= 3` on a `source_id` cascade-quarantines all remaining unverified priors from that source.
- Evidence gate: Unit tests verifying non-clobber precedence, passive static-fact confirmation/contradiction, active procedural postcondition promotion/quarantine, SHA-256 patch demotion, and `source_id` cascade quarantine.
- Duplication: Generalizes `crates/maelstrom-w101/src/catalog_provenance.rs` and complements `crates/maelstrom-core/src/hypothesis_ledger.rs` across all games. Zero new crates.
- Status: **built offline** (`dd5d87fa` `external_prior.rs` & `apply_external_priors` + `d1b33b09` runtime wiring).

#### `PROP-AOB-SIGNATURE-SCAN-01` — read-only wildcard AOB + RIP-relative RVA pattern resolver (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/memory_plane.rs`) + control (`crates/maelstrom-platform/src/attachment_lifecycle.rs`, `crates/maelstrom-platform/src/bedrock_build.rs`).
- Intent: Extend `MemoryBindingSpec` with optional read-only wildcard byte-signature patterns (`"48 8B 05 ?? ?? ?? ??"` + RIP-relative displacement extraction) scanned over mapped `.text` bytes on `MinorDrift` / `MajorDrift` to propose updated `Candidate` RVAs when a client patches. Strictly read-only (`0` memory writes); recovered RVAs stage as `BindingStatus::Candidate` and require explicit verification before `require_verified_status: true` admission.
- Evidence gate: Offline synthetic PE/buffer tests verifying exact match, wildcard masking, RIP-relative target calculation, ambiguous multi-hit fail-closed refusal (`NeedsRecheck`), and zero writes.
- Duplication: Closes the remaining anti-breakage gap in `PROP-MEM-AUTO-01` and `PROP-ATTACH-01`. Zero new crates.
- Status: **built offline** (`fa3b9ab4` `AobSignatureSpec` in `memory_plane.rs` + `d1b33b09` `HostAttachmentLifecycle::recover_profile_bindings_on_drift`).

#### `PROP-ENGINE-AUTOPROFILER-01` — engine-family auto-profiler, 3-tier `PrimingTier` ladder, and passive-first `MenuGraphSpec` transition plotter (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/native_lexicon.rs`, `crates/maelstrom-core/src/ui_transaction.rs`, `crates/maelstrom-core/src/onboard_packet.rs`) + control (`crates/maelstrom-platform/src/onboard.rs`, `crates/maelstrom-platform/src/minecraft_save.rs`, `crates/maelstrom-platform/src/bedrock_build.rs`).
- Intent: Add a read-only `EngineFamilyProfiler` classifying directory/config signatures into 7 engine families (`UnityMono`, `UnityIl2Cpp`, `UnrealPak`, `GodotPck`, `GamebryoWad`, `BedrockUwp`, `GenericWin32Web`), importing `.ini`/`.cfg`/`options.txt` keybinds as `ExternalPrior` `Candidate` bindings, and selecting `PrimingTier` (`Tier1FullPrimed | Tier2SurfacePrimed | Tier3ZeroPrimed`). Wire a closed-loop `MenuGraphSpec` transition plotter (`Makes -> Makes Up -> Plots -> Responds -> Consumes`) that records `(ScreenHash_A, Affordance, ScreenHash_B)` edges passively from human play under `Observe` (zero OS input) and—only under an explicit owner-scoped `Play` lease with pinned `HWND` and reversible-key whitelist—supports bounded probe discovery, staging all learned edges into `CandidatePatchSet` overlays.
- Evidence gate: Offline fixture tests across all 7 engine signatures, Tier 1/2/3 graceful degradation, zero-input enforcement under `Observe`, and `CandidatePatchSet` staging (never silently rewriting `Verified` manifests).
- Duplication: Consolidates `PROP-ONBOARD-ATTACH-01`, `PROP-AUTOFILL-RUST-01`, and `PROP-UI-TX-01` into one zero-ordeal onboarding ramp. Zero new crates.
- Status: **built offline** (`fa3b9ab4` `engine_profiler.rs` + `profile_engine_workspace` MCP tool).

#### `PROP-STUDIO-ECS-INSPECTOR-01` — Studio Shadow-ECS, `[A#]` affordance, `TrustLevel` prior, and action-span scrubber inspector (`built offline`)
- Layer: presentation (`crates/maelstrom-ide/src/studio_shell.rs`) reading `crates/maelstrom-core/src/{native_lexicon.rs, repro_bundle.rs, multi_radix_frame.rs}`.
- Intent: Add a read-only diagnostic tab in Rust Studio (`maelstrom-rust-preview.exe`) visualizing the active/replayed 5-Domain `ShadowEcsWorld` tree (`/world` & `/ui`), current `[A#]` `LegalAffordance` set, active `ExternalPrior` `TrustLevel` badges, `PrimingTier`, optional `16×16` telemetry atlas, and a backward/forward Action-Span Scrubber (`Frame_Before -> Affordance -> Causal Delta`).
- Evidence gate: Headless `egui` / `maelstrom-ide` unit test verifying zero-panic rendering of empty, dual-plane `Confirmed`, `NeedsRecheck`, and multi-span replay fixtures with zero actuation triggers.
- Duplication: Extends `PROP-RUST-UI-01` and `PROP-REPLAY-IDX-01` (alongside Diego Observer and Draft Pack Workshop). Zero new crates.
- Status: **built offline** (`0a3c030b` `ShadowEcsInspectorState` & Action-Span Scrubber in `crates/maelstrom-ide/src/studio_shell.rs`).

### Explicitly Rejected / Constrained Brainstorm Ideas (Per `AGENTS.md` Boundaries)
- **Rate-limited Marionette memory writes (`write_value` / `freeze`):** **Rejected.** `AGENTS.md` and `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md` permit read-only client-side diagnostics only; memory writes, freezing, and packet injection remain prohibited.
- **Unattended Tier-3 "Poke & Observe" probing under `Observe` or auto-saving `Verified` profiles directly to disk:** **Constrained.** Under `Observe`, Tier-3 discovery is strictly passive (`mimicry.rs` watching human play); active probing requires an explicit `Play` lease + reversible-only whitelist, and all learned discoveries stage as `CandidatePatchSet` overlays pending replay/admission gates.
- **RGB image / visual atlas as canonical state source of truth:** **Rejected.** `ShadowEcsWorld` + `MultiRadixStateFrame` remain canonical; visual atlases and VLM Set-of-Mark overlays are strictly cold-path / optional subscribers.
- **Windows Task Scheduler / cross-desktop automation sessions:** **Rejected.** `AGENTS.md` prohibits Task Scheduler desktop-boundary launches; all runs remain in `WinSta0\Default` under one `GameInputLease`.

### 3-Way Reality Audit Matrix (Earlier `PROP-*` vs. Already Real in Rust vs. Missing Delta)

Approximately ~70% of the underlying primitives from earlier proposals are already built and offline-gated in Rust. The table below isolates the exact remaining delta so implementation avoids duplicating existing crates or modules:

| 2026-12-06 Proposal | Earlier `PROP-*` Overlap | Already Real in Rust *(Offline-Verified)* | Exact Missing Delta to Build |
| --- | --- | --- | --- |
| `PROP-NATIVE-LEXICON-01` | `PROP-ADAPTER-01`, `PROP-UI-STATE-01`, `PROP-M2M-BUS-01` | `native_lexicon.rs`, `games/{w101,minecraft,dodge}/lexicon.json`, `xtask` (`131` refs), MCP `inspect_shadow_ecs_skeleton` (`8774c959`) | None offline (live qualification remains separate). |
| `PROP-WORLD-AFFORDANCE-BRAIN-01` | `PROP-UNIVERSAL-GOAL-01`, `PROP-AFFORDANCE-01`, `PROP-FNREQ-01` | 12 `CapabilityVerb`s, `UniversalGoal`, `BuildSpec`, `WorkspacePortfolioScheduler`, `OperationEnvelopeV1`, `ontology.rs::AffordanceKind` | Dynamic `MacroPhase` + `SpaceTimeTopology` ECS singletons, `ObjectiveEconomyResource`, per-tick `Vec<LegalAffordance>` synthesis, game-agnostic `EmulatorBrain`, and `SurfaceAdapter` lowering to `Command`. |
| `PROP-ECS-MULTIRADIX-BRIDGE-01` | `PROP-UI-STATE-01`, `PROP-CLASSIC-ML-01` | `MultiRadixStateFrame`, `TernaryBitPlane64x64`, `rw_proposals[0..64]`, `16×16` ViT canvas (`multi_radix_frame.rs`), `TernaryHv10k`/`OnlineTernarySom` (`ternary_hdc.rs`) | Zero-pixel `ShadowEcsWorld -> MultiRadixStateFrame` projector mapping Domains 1–5 into the 4 `SpatialCanvasZone` bands & `rw_proposals[0..64]`. |
| `PROP-VLM-SOM-COMPOSITOR-01` | `PROP-ORGANELLE-01`, `PROP-DISTILL-01` | 5-tier `intelligence_ladder.rs`, `HardFlow` (`multiview_agreement.rs`), `CandidatePatchSet` (`virtual_patch.rs`), `DiagnosticCycleBreaker` | `OverlayAnchor` on `ShadowEntityNode`, cold-path pure-Rust 3-layer BGRA SoM compositor (`5×7` embedded font), and structured `rule_candidate` compiler into `CandidatePatchSet`. |
| `PROP-EXTERNAL-PRIOR-TRUST-01` | `PROP-KNOWLEDGE-INGEST-01`, `PROP-W101-BUILD-REALIGN-01` | W101 `catalog_provenance.rs`, `hypothesis_ledger.rs`, `knowledge_index.rs` | Game-neutral `ExternalPrior` store (`StaticFact` + `ProceduralStrategy`), 6-rung `TrustLevel`, SHA-256 `StaleVerified` demotion, and `source_id` cascade quarantine (`>= 3` contradictions). |
| `PROP-AOB-SIGNATURE-SCAN-01` | `PROP-MEM-AUTO-01`, `PROP-ATTACH-01` | `Win32ReadOnlyMemoryReader`, static-RVA `memory_plane.rs`, PE64/Appx SHA-256 drift (`bedrock_build.rs`) | Read-only wildcard AOB (`"48 8B 05 ?? ?? ?? ??"`) + RIP-relative RVA pattern resolver in `memory_plane.rs` staging recovered offsets as `Candidate`. |
| `PROP-ENGINE-AUTOPROFILER-01` | `PROP-ONBOARD-ATTACH-01`, `PROP-AUTOFILL-RUST-01`, `PROP-UI-TX-01` | `AttachPacket`, `BindingDiscoveryEngine` (`mimicry.rs`), `skeleton_autofill.rs`, `MenuGraphSpec`, `minecraft_save.rs` (`options.txt`) | 7-family `EngineFamilyProfiler` (folder/config -> starter `GameLexiconPack`), `PrimingTier` (`Tier1/2/3`) degradation ladder, and passive-first `MenuGraphSpec` transition plotter staging `CandidatePatchSet`. |
| `PROP-STUDIO-ECS-INSPECTOR-01` | `PROP-RUST-UI-01`, `PROP-REPLAY-IDX-01` | Rust Studio (`studio_shell.rs` with Diego Observer, Draft Pack Workshop, `OnboardingWizardState`, `mpck.verify`), `repro_bundle.rs` | Read-only Studio tab for 5-Domain `ShadowEcsWorld`, `[A#]` affordances, `TrustLevel` priors, `PrimingTier`, optional `16×16` atlas, and `Frame_Before -> Affordance -> Causal Delta` span scrubber. |

### Maximum-Efficiency 3-Wave Execution Plan (Zero New External Crates)

To minimize duplicate refactors of `ShadowEcsWorld` and keep each gate pass bounded and disjoint:

1. **Wave E1 — Core 5-Domain Spine (`maelstrom-core` + `games/*/lexicon.json`):**
   Build `PROP-WORLD-AFFORDANCE-BRAIN-01` + `PROP-ECS-MULTIRADIX-BRIDGE-01` + `PROP-EXTERNAL-PRIOR-TRUST-01` together in one coherent `kernel` pass (`native_lexicon.rs`, `external_prior.rs`, `multi_radix_frame.rs` bridge), proving cross-game `EmulatorBrain` parity across W101 (exploration + turn-based combat), Minecraft, and Dodge.
2. **Wave E2 — Cold-Path VLM SoM, AOB Recovery, & Auto-Profiler (`maelstrom-core` + `maelstrom-platform`):**
   Build `PROP-VLM-SOM-COMPOSITOR-01` + `PROP-AOB-SIGNATURE-SCAN-01` + `PROP-ENGINE-AUTOPROFILER-01` on top of Wave E1's `WorldFrame`/`LegalAffordance`/`ExternalPrior` types (`vlm_som_compositor.rs`, `memory_plane.rs`, `engine_profiler.rs`, wired into `mcp_host.rs` `Observe` tools so `unused_modules.txt` stays at `1`).
3. **Wave E3 — Control Plane Observability (`maelstrom-ide`):**
   Build `PROP-STUDIO-ECS-INSPECTOR-01` in `crates/maelstrom-ide/src/studio_shell.rs` (disjoint `presentation` ring) with headless `egui` unit tests covering `Confirmed`, `NeedsRecheck`, `ExternalPrior` quarantine, and multi-span scrubbing.

---

## 2026-12-07 Session Harvest — 1-Click Tray Pipe Supervisor, Remote/Mobile Gateway, Contract-Gated Studio Steward, & 3-Locality Intelligence Provider (HEAD `06229d5c`)

### Extracted Proposals (2026-12-07)

#### `PROP-TRAY-SUPERVISOR-01` — 1-click `WinSta0\Default` taskbar tray supervisor, shadow-binary hot-reload, and cross-environment MCP-to-pipe bridge (`built offline`)
- Layer: control / bootstrap (`crates/maelstrom-platform/src/{tray_host.rs, runner_main.rs, deck_pipe_server.rs, rust_installer.rs}`).
- Intent: Desktop/Start-Menu `WinSta0\Default` tray supervisor (`TrayHostController`, zero `schtasks`) spawning `--serve-pipe ... --with-ll-hooks` from a shadow copy (`maelstrom-runner-live.exe`) so rebuilds never hit Windows `.exe` locks; adds hash-verified `"host-reload"` pipe verb (refuses reload while `lease_held` or `!actuator_clean`, swaps verified binary, preserves durable journals) and exposes the deterministic named pipe to both local Studio and sandboxed agents (`--serve-mcp`).
- Evidence gate: Offline SHA-256 verification before swap, refusal while lease/keys active, journal continuity across reload, and unsigned/tampered binary rejection.
- Duplication: Extends `tray_host.rs`, `deck_pipe_server.rs`, and `rust_installer.rs`; preserves single `UserInputLease`.
- Status: built offline (`stage_verified_shadow_runner` in `tray_host.rs` + `"host-reload"` in `deck_pipe_server.rs`; live tray cutover open).

#### `PROP-REMOTE-GATEWAY-01` — authenticated Tailscale/TLS "Remote Play" and mobile companion gateway (`built offline`)
- Layer: control (`crates/maelstrom-platform/src/{remote_gateway.rs, data_server.rs, deck_pipe_server.rs, mcp_host.rs}`).
- Intent: Opt-in authenticated gateway in front of `LoopbackBroadcastServer` and `RustJobDeckHost::handle_command` (bound to Tailscale/WireGuard or paired mTLS/Bearer QR/PIN device tokens — never unauthenticated raw LAN TCP). Maps paired devices to `McpToolPrivilege` ceilings (`Observe` live HUD/Constellation/SoM stream; `Propose` card stacking, `deck-add`/`deck-remove`, schedule edits, `pause`/`stop`; gated `Actuate`). Local human sovereignty always wins (`<50 ms` `WH_KEYBOARD_LL`/`WH_MOUSE_LL` takeover, `Escape` hard-stop, `F12` Boss-Key, 60s wait-for-focus + 3s countdown, and `keep_out_semantics`). Any future TLS/WebSocket crate in `control` requires a 4-vector rubric verdict first (`0/0/0/0` preserved in `kernel`).
- Evidence gate: Unauthenticated/expired/under-privileged token rejection (`0` mutations), `EgressPolicy::LocalOnly` binding check, `<50 ms` remote `stop` key release, and local `human_takeover`/`hard_stop` overriding remote `Actuate`.
- Duplication: Reuses `RustJobDeckHost` JSON contracts and `LoopbackBroadcastServer`; zero second mobile API or second input owner.
- Status: built offline (`remote_gateway.rs` + `"remote-gateway-authorize"` in `deck_pipe_server.rs`; external TLS listener crate deferred pending 4-vector admission).

#### `PROP-STUDIO-STEWARD-01` — contract-gated in-house Studio Steward (`StewardContextSnapshot -> StewardProposal`) and 3-locality intelligence provider router (`SameHost | RemoteHost | RemoteService`) (`built offline`)
- Layer: kernel contracts (`crates/maelstrom-core/src/{intelligence_ladder.rs, privacy_gate.rs, virtual_patch.rs, replay_scorecard.rs}`) + control provider router (`crates/maelstrom-platform/src/{menu_vlm.rs, steward_provider.rs}`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`).
- Intent:
  - **Contract-Only Foreman:** Context-injected (`StudioView`, `playhead_tick`, `MarionetteDetent`/`OnboardPermissionMode`, selected `CardSpec`/`BuildSpec`, recent Dashcam ring-buffer faults, active `NativeLabel` leaves) emitting typed `StewardProposal` diffs (`Explain`, `PatchCard`, `PatchTuningTable`, `TagReplaySpan`, `TriageEvidenceBatch`) — never raw OS input. Every `PatchCard`/`PatchTuningTable` stages as `BindingStatus::Candidate` (`CandidatePatchSet`), runs offline shadow replay (`replay_scorecard.rs`) before rendering inline (`Preview in Shadow` / `Apply to Draft` / `Discard`), and passes `TruthGateInput` (ignoring `reported_model_confidence`).
  - **3-Locality Intelligence Provider Router (Pattern-Ported from Aaroneous & Devtools `steward`):** Routes `StewardToolCall` across `SameHost` (`127.0.0.1` Ollama/llama.cpp/STT, gated by `steward::model_hub`-style VRAM/RAM + game/WGC headroom arithmetic and `devtools_ops::management` quiet windows), `RemoteHost` (private LAN `192.168.*`/`10.*` or allowlisted Tailscale `100.64.0.0/10` secondary Ubuntu GPU/STT node — zero local GPU contention, permitted under `EgressPolicy::LocalOnly`), and `RemoteService` (HTTPS frontier APIs — Gemini/Claude/OpenAI-compatible, hard-blocked under `EgressPolicy::LocalOnly` or `ContentRating::Nsfw`, PII/path-redacted via `repro_redact_text` under `Standard`, with automatic `RemoteService -> RemoteHost -> SameHost -> Tier0..Tier2` fallback). Uses `steward::local_verification`-style numbered job attempts to drop stale replies when playhead/revision advances.
  - **Content-Neutral `InferenceProvider` & `RefusalTrap` Recovery:** Zero-opinion OpenAI-compatible endpoint contract (`Standard Local`, `Unrestricted Dev / QA (Abliterated Recommended)`, `Air-Gapped Local Only`; never bundling model weights in-repo). Supports constrained grammar decoding (`guided_json` / GBNF) to prevent schema drift, pairs with a `RefusalTrap` classifier that catches moralizing text refusals or HTTP content-policy blocks (preventing parser poisoning) and auto-routes that workspace to `RemoteHost`/`SameHost` unrestricted workers or `Tier0..Tier2` surface heuristics, and strips raw framebuffer JPEGs/OCR strings from sanitized exports (`repro_bundle.rs`) unless `"Include Raw Media"` is explicitly checked.
  - **Progressive UI Presence:** Phase 1 ships zero-clutter text `Ctrl+K` inline command bar + 320px collapsible Steward drawer in `studio_shell.rs` (and mobile text check-ins via `PROP-REMOTE-GATEWAY-01`); Phase 2 adds opt-in `Ctrl+Space` push-to-talk STT replay tagging (`TagReplaySpan`) in `CO-PILOT` mode.
- Evidence gate: `EgressPolicy` unit tests (`LocalOnly` allows `SameHost` + allowlisted `RemoteHost` LAN/Tailscale and blocks `RemoteService` with `0` bytes sent), `SameHost` VRAM headroom refusal test, `Candidate`-only diff + shadow replay pass-rate attachment test, and stale-attempt rejection test.
- Duplication: Unifies `intelligence_ladder.rs`, `privacy_gate.rs`, `menu_vlm.rs`, `vlm_som_compositor.rs`, `virtual_patch.rs`, `studio_shell.rs`, and pattern imports from `docs/AARONEOUS_MAELSTROM_REUSE_REVIEW.md` with zero cross-repo Cargo dependency.
- Status: built offline (`steward_provider.rs`, `StewardDrawerState` stale-attempt guard in `studio_shell.rs`, and `"steward-route-eval"` in `deck_pipe_server.rs`; Phase 2 STT push-to-talk parked).

#### `PROP-STUDIO-PROGRESSIVE-UI-01` — 4-ring progressive UI viewport filter (`Player | Tinkerer | Tuner | Architect`), `EnvironmentCapabilities` probe, & Universal Cortex flywheel (`built offline`)
- Layer: kernel contracts (`crates/maelstrom-core/src/{native_lexicon.rs, external_prior.rs, intelligence_ladder.rs}`) + control probe (`crates/maelstrom-platform/src/resident_data_plane.rs`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`).
- Intent:
  - **Simplicity as a Viewport Filter (`UserExperienceRing`):** One single `contracts` runtime underneath; `StudioScaleProfile` (`Player = 0`, `Tinkerer = 1`, `Tinkerer -> Tuner = 2`, `Architect = 3`) filters visible Studio panes without maintaining separate codebases. Every workspace boots in `CO-PILOT` (`Observe`) with 3 starter cards (`Dismiss Modal`, `Idle Watchdog`, `Quick Macro`), `● Watch & Draft`, plain-English fault footers linking directly to 3s Dashcam clips + `[Fix Timing]`/`[Re-pick Screen Target]`, and `ArcSwap` `SHADOW` preview + infinite Undo.
  - **Hardware & Target Elasticity (`EnvironmentCapabilities`):** Startup probe auto-detects `local_gpu_wgpu`, `virtual_display_available`, `remote_teacher_node` (LAN/Tailscale Ollama/faster-whisper), `voice_stt_ready`, and `max_allowed_detent` — collapsing to the Transparent In-Game Mini-HUD on fullscreen laptops or lighting up multi-monitor `egui_dock` tear-offs + `RemoteHost` STT on dual-machine setups. `SemanticKey` conditions degrade seamlessly from `MarionetteDetent >= 1` memory reads to Maelstrom surface pixel/HDC estimators on `MinorDrift` or `0: Surface Only`.
  - **Self-Compounding Flywheel:** Splits the Vault into `/workspaces/<target>/` and `/cortex/universal/` so verified cross-game mechanics (radial cooldowns, dialog trees, low-friction counter-steer, stuck-recovery) feed Tier-3 zero-shot onboarding, while `CompiledIntelligencePromotion` (`Tier4 -> Tier0`) compiles confirmed spans into deterministic `LogicRung` ASTs.
- Evidence gate: `StudioScaleProfile` ring-gating tests (`Player` hides `Architect` panes while keeping `CardSpec` + `.mpck` + `MarionetteDetent` active), `SemanticKey` graceful memory-to-surface fallback test, and plain-English fault translator coverage.
- Duplication: Extends `studio_shell.rs`, `intelligence_ladder.rs`, `external_prior.rs`, and `resident_data_plane.rs` with zero second UI or second runtime.
- Status: built offline (`UserExperienceRing`, `visible_panes_for_ux_ring`, and `translate_fault_plain_english` in `studio_shell.rs`).

#### `PROP-EPIGENETIC-TRAITS-01` — `TraitArtifact` inheritance binding, GBNF symbol transducer, perceptual embedding cache, & offline consolidation (`built offline`)
- Layer: kernel contracts (`crates/maelstrom-core/src/{epigenetic_traits.rs, intelligence_ladder.rs, native_lexicon.rs, external_prior.rs, ternary_hdc.rs}`) + control (`crates/maelstrom-platform/src/mpck_tools.rs`).
- Intent:
  - **Unified `TraitArtifact` & Fitness Pruning:** Bind symbolic `LogicRung` ASTs, View C 2D tuning surfaces, memory-mapped micro-model weights (`1M–25M` SSM/MLP/ONNX), and hierarchical LoRA/prefix pointers under one `TraitArtifact` envelope governed by evolutionary Fitness (`postcondition_hits / invocations`, latency, human overrides) and `MarionetteDetent` ceilings.
  - **Dynamic GBNF & Semantic Transducer:** Compile active `NativeLabel` / `CardSpec` schemas into GBNF/JSON-Schema grammars at request time, and translate internal `u32` IDs/addresses <-> semantic paths (`obs.vital.health_ratio`) at the model boundary.
  - **Perceptual Embedding Cache & Offline Consolidation:** Sub-5ms associative nearest-neighbor reflex short-circuit (`ternary_hdc.rs` / embedding index) before waking System-2 VLMs; idle/offline consolidation runs contrastive negative mining (`Deny`/`Correct` verdicts), symbolic `JSR` compression, and golden-replay canary gating, stamping every artifact with `ModelHash + AdapterLineage + PromptSchemaVersion`.
- Evidence gate: Dynamic GBNF schema round-trip, `u32 <-> NativeLabel` transducer parity, fitness-score suppression on repeated misfire, and golden-replay canary refusal on regression.
- Duplication: Extends `intelligence_ladder.rs`, `ternary_hdc.rs`, `external_prior.rs`, and `mpck_tools.rs`; zero bundled weights.
- Status: built offline (`epigenetic_traits.rs` + `"epigenetic-trait-eval"` in `deck_pipe_server.rs`).

#### `PROP-VALENCE-GOVERNOR-01` — homeostatic `ValenceState` + `IntentAllocation` runtime modulation & synaptic advantage tagging (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{gamer_cognition.rs, intelligence_ladder.rs, anytime_budget.rs, native_lexicon.rs}`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`).
- Intent: Separate deterministic/model weights from a 60Hz **Homeostatic Governor** (`IntentAllocation` operator stance weights `[survival, speed, yield, stealth, curiosity]` + `ValenceState` `[pain_level, award_momentum, epistemic_uncertainty]`). Outputs `GovernorFrame` (`reflex_vs_deliberative_ratio`, `caution_threshold_scale`, and routing bias logits) so the exact same Deck/specialist roster shifts smoothly between fast compiled Rust/SSM overdrive and careful System-2 deliberation, and tightens survival thresholds under `pain_level` spikes without recompiling. Stamps `(IntentAllocation, ValenceState, ΔValence)` onto `.mpck` frames as advantage weights for offline consolidation.
- Evidence gate: Deterministic governor tests proving `pain_level` spikes raise `caution_threshold_scale` and shift `reflex_vs_deliberative_ratio` toward caution, `IntentAllocation` presets alter routing cleanly, and `.mpck` round-trips advantage metadata.
- Duplication: Extends `intelligence_ladder.rs` and `anytime_budget.rs`.
- Status: built offline (`gamer_cognition.rs` `evaluate_homeostatic_governor` + `"gamer-governor-eval"` in `deck_pipe_server.rs`).

#### `PROP-EGOCENTRIC-UMWELT-01` — first-person `EgocentricFrame`, `RealityMode` phase switch, & predictive-coding efference copy (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{gamer_cognition.rs, native_lexicon.rs, multi_radix_frame.rs}`) + control (`crates/maelstrom-platform/src/attachment_lifecycle.rs`).
- Intent: Project fused Maelstrom (exteroception) + Marionette (interoception/proprioception) telemetry into a first-person `EgocentricFrame` (`RealityMode::{EmbodiedAvatar, DiegeticInterface, DesktopMetaSpace}`) using body-relative polar `RelativePercept` coordinates `(distance_norm, angle_rad_from_gaze, elevation_norm)` rather than raw screen `(x, y)` pixels during in-world play. Pairs motor commands with a lightweight forward efference copy (`agency_discrepancy` in `[0.0, 1.0]`) to detect stuns, focus loss, or snags immediately and escalate `epistemic_uncertainty`.
- Evidence gate: Body-relative polar projection tests across `EmbodiedAvatar` vs `DiegeticInterface` vs `DesktopMetaSpace` transitions, and `agency_discrepancy` escalation on commanded-vs-observed motion mismatch.
- Duplication: Extends `native_lexicon.rs` (`MacroPhase` + `SpaceTimeTopology`) and `attachment_lifecycle.rs`.
- Status: built offline (`gamer_cognition.rs` `EgocentricFrame`, `project_screen_to_egocentric_percept`, and `compute_agency_discrepancy`).

#### `PROP-DIGITAL-TWIN-01` — 3-layer Behavioral Digital Twin (`Twin + Role Mask + Assist Blend`), `ΔTwin` shadow-prediction, & 5 human emulation dimensions (`built offline`)
- Layer: kernel contracts (`crates/maelstrom-core/src/{digital_twin.rs, mimicry.rs, intelligence_ladder.rs}`) + control (`crates/maelstrom-platform/src/mpck_tools.rs`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`).
- Intent:
  - **3-Layer Identity Stack (`DigitalTwinProfile`):** Layer 0 (`SomaticTwinParams`: Fitts velocity/overshoot, log-normal visual-reaction `mu`/`sigma`, key dwell/overlap, idle restlessness), Layer 1 (`IntentAllocation` Character/Role Mask), and Layer 2 (`cyborg_optimization_blend` `0.0..1.0` dial between pure Twin cadence and frame-perfect deterministic execution).
  - **Live `CO-PILOT` Shadow-Prediction:** Predicts user's next `250–1000 ms` chunk (`Predicted_User_ActionChunk`) while human holds controls; low `ΔTwin` error folds into running moments and drops redundant frames, while divergence spikes flag 4s Dashcam spans for Socratic micro-pinning (`DPO` preference pairs + `UNLESS` causal rules).
  - **5 Human Emulation Dimensions:** Simulated Fovea (`150–350 ms` peripheral saccade delay unless acoustic spike), Idle Fidget Kinematics during `TON` waits, Bounded Working Memory decay/refresh prompts, `ValenceState`-correlated tempo/jitter, and Social/Diegetic proximity buffer.
- Evidence gate: `DigitalTwinProfile` serialization + `cyborg_optimization_blend` interpolation tests, `ΔTwin` divergence flagging test, and Studio Twin Alignment Meter rendering.
- Duplication: Extends `mimicry.rs`, `mpck_tools.rs`, and `studio_shell.rs`.
- Status: built offline (`digital_twin.rs` + `"digital-twin-eval"` in `deck_pipe_server.rs`).

#### `PROP-METABOLIC-REFINERY-01` — single-pass `.mpck` Metabolic Refinery, Reentrant I/O (`SelfEmissionFeedback` / Phantom Retina), & Dual-Speed Think-Space (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{metabolic_refinery.rs, native_lexicon.rs, multi_radix_frame.rs, vlm_som_compositor.rs}`) + control (`crates/maelstrom-platform/src/mpck_tools.rs`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`).
- Intent:
  - **Single-Pass Fractional Refinery (`RefineryYield`):** When `.mpck` ring-buffer segments expire, one pass routes (1) repeated causal transitions -> Canonical Quotienting (`Key`/`EntityId` stripped to somatic invariants + `/cortex/universal/` binding), (2) zero-surprise cruising -> `SomaticTwinParams` statistical folding + raw-frame purge, (3) `Pain`/fault spans -> `DPO` negative pairs + `FaultInjector` templates + 2–3s keyframe crop, and (4) unacted background motion -> sparse 64×64 delta/spectrogram invariance samples.
  - **Reentrant I/O (`ReentrantSignal`):** `SelfEmissionFeedback` feeds emitted actions/cards/monologue tokens back into the forward predictor for 5–10-step counterfactual rollouts; `InputReconstruction` (Phantom Retina) renders believed hazards/affordances back onto the Studio viewport so human corrections recycle straight into the Refinery.
  - **Dual-Speed Inner Monologue & Think-Space (`ThinkSpaceNode`):** 10–60Hz zero-token sub-vocal symbolic log + sparse deliberative voice on novelty, surfaced on a draggable `egui-snarl` Think-Space scratchpad (`Observation Pin`, `Phantom Reconstruction`, `Draft Primitive Node`).
- Evidence gate: `RefineryYield` byte-reclamation + canonical quotienting test, counterfactual rollout zero-OS-input test, and `ThinkSpaceNode` pin/GC immunity test.
- Duplication: Extends `mpck_tools.rs`, `vlm_som_compositor.rs`, and `studio_shell.rs`.
- Status: built offline (`metabolic_refinery.rs` + `"refinery-distill-segment"` in `deck_pipe_server.rs`).

#### `PROP-TACTICAL-GLASS-01` — Semi-Permeable Tactical Glass (`WDA_EXCLUDEFROMCAPTURE` + `WS_EX_NOACTIVATE`), `MAELSTROM_INPUT_MAGIC` split, & 4 overlay modes (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/focus_mux.rs`) + control (`crates/maelstrom-platform/src/{ll_input_hooks.rs, overlay_window.rs, safe_input_actuator.rs}`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`).
- Intent: Render an external `egui` Tactical Glass overlay without DLL swapchain injection: `WS_EX_NOACTIVATE` + dynamic `WS_EX_TRANSPARENT` (`WM_NCHITTEST`), `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` so WGC/DXGI capture never sees the glass, and `MAELSTROM_LL_EXEMPT_TAG` (`0x4D41_454C` `"MAEL"`) dual-cursor split (`DualCursorTelemetry`) across 4 modes (`PassThroughAr`, `SemiPermeableWidgets`, `TelestratorLaser` modifier-held lasso/pie tagging, `FullGlassIntercept`) and 3 `ActuationChannel` tiers (`VirtualGamepadViGEm`, `BackgroundWindowMsg`, `MultiplexedSendInput`).
- Evidence gate: Capture-exclusion verification, `MAELSTROM_LL_EXEMPT_TAG` vs human cursor split test, and zero `WM_KILLFOCUS` activation on widget clicks.
- Duplication: Extends `ll_input_hooks.rs` (`MAELSTROM_LL_EXEMPT_TAG` already implemented) and `overlay_window.rs`.
- Status: built offline (`apply_tactical_glass_capture_cloak` + `tactical_glass_nchittest_code` in `overlay_window.rs` & `focus_mux.rs`; live DWM WGC cloaking soak open).

#### `PROP-FOCUS-MUX-01` — Preemptive `FocusMux` Context-Switch Multiplexer & Proxy Passthrough (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/focus_mux.rs`) + control (`crates/maelstrom-platform/src/{safe_input_actuator.rs, deck_pipe_server.rs}`).
- Intent: Formalize `FocusOwner::{GlassSurface, TargetBurst, ProxyPassthrough}`, `SavedHumanContext`, and `FocusMuxConfig` (`prefer_focusless_bridge: true`, `human_quiet_threshold_ms`, `max_burst_window_ms`) under the Single Authoritative Input Owner. Prefers focusless bridges (`ViGEm`/`PostMessage`) and borderless windowed mode first; for `SendInput`-strict targets, snapshots human cursor/caret context, performs `1–4 ms` bursts during `80–150 ms` quiet windows, and preempts in `<1 ms` on any physical HID delta (replaying buffered keystrokes cleanly to the glass). **Boundary constraint:** `WM_KILLFOCUS` suppression hooks remain prohibited at `Detent 0–1` and on anti-cheat clients per `AGENTS.md`.
- Evidence gate: `<1 ms` hardware preemption + `SavedHumanContext` restore test, buffered keystroke replay test, and zero-input-leakage during `GlassSurface` typing.
- Duplication: Extends `safe_input_actuator.rs` (`UserInputLease`) and `deck_pipe_server.rs` (`wait_for_foreground_and_countdown`).
- Status: built offline (`focus_mux.rs` + `"focus-mux-eval"` in `deck_pipe_server.rs`).

### 3-Way Reality Audit Table (2026-12-07)

| Proposal | Already Real in Rust / Reviewed in Docs | Exact Missing Delta |
| --- | --- | --- |
| `PROP-TRAY-SUPERVISOR-01` | `tray_host.rs` (`TrayHostController`), `runner_main.rs` (`--serve-pipe`), `rust_installer.rs` | Shadow-binary launcher (`maelstrom-runner-live.exe`), SHA-256-verified `"host-reload"` verb, and desktop/Start-Menu 1-click entry. |
| `PROP-REMOTE-GATEWAY-01` | `LoopbackBroadcastServer` (`--broadcast-port`), `RustJobDeckHost::handle_command`, `McpToolPrivilege` | Authenticated Tailscale/TLS WebSocket gateway, QR/PIN device pairing, and mobile `Observe`/`Propose`/gated-`Actuate` client. |
| `PROP-STUDIO-STEWARD-01` | `intelligence_ladder.rs`, `privacy_gate.rs`, `menu_vlm.rs`, `virtual_patch.rs`, `studio_shell.rs`, `AARONEOUS_MAELSTROM_REUSE_REVIEW.md` | `StewardContextSnapshot`/`StewardProposal` contracts, 3-locality `IntelligenceEndpointSpec` router (`SameHost`/`RemoteHost`/`RemoteService`), `Ctrl+K` + drawer UI, and Phase 2 `Ctrl+Space` STT tagging. |
| `PROP-STUDIO-PROGRESSIVE-UI-01` | `studio_shell.rs`, `intelligence_ladder.rs`, `external_prior.rs`, `resident_data_plane.rs` (`ArcSwap`), `memory_plane.rs` | `UserExperienceRing` (`Player..Architect`) viewport filter, `EnvironmentCapabilities` startup probe, plain-English fault translator, and `/cortex/universal/` prior split. |
| `PROP-EPIGENETIC-TRAITS-01` | `intelligence_ladder.rs`, `ternary_hdc.rs`, `external_prior.rs`, `mpck_tools.rs` | `TraitArtifact` fitness pruning, dynamic GBNF/`NativeLabel` transducer, perceptual embedding cache, and offline consolidation + lineage stamping. |
| `PROP-VALENCE-GOVERNOR-01` | `intelligence_ladder.rs`, `anytime_budget.rs`, `mpck.rs` | `IntentAllocation` + `ValenceState` -> `GovernorFrame` (`reflex_vs_deliberative_ratio`, `caution_threshold_scale`) and `.mpck` advantage tagging. |
| `PROP-EGOCENTRIC-UMWELT-01` | `native_lexicon.rs` (`MacroPhase`), `multi_radix_frame.rs`, `attachment_lifecycle.rs` | `EgocentricFrame` (`RealityMode`), body-relative polar `RelativePercept`s, and predictive-coding `agency_discrepancy` efference copy. |
| `PROP-DIGITAL-TWIN-01` | `mimicry.rs`, `mpck_tools.rs`, `studio_shell.rs` | `DigitalTwinProfile` (`SomaticTwinParams` + `IntentAllocation` + `cyborg_optimization_blend`), `ΔTwin` divergence + Socratic pinning, and 5 human emulation dimensions. |
| `PROP-METABOLIC-REFINERY-01` | `mpck_tools.rs`, `vlm_som_compositor.rs`, `studio_shell.rs` | Single-pass `RefineryYield` + Canonical Quotienting, `ReentrantSignal` (Phantom Retina), and `ThinkSpaceNode` scratchpad. |
| `PROP-TACTICAL-GLASS-01` | `ll_input_hooks.rs` (`MAELSTROM_LL_EXEMPT_TAG`), `overlay_window.rs` | `WDA_EXCLUDEFROMCAPTURE`, `WS_EX_NOACTIVATE` + dynamic `WS_EX_TRANSPARENT`, `MembranePermeability` 4 modes, and `DualCursorTelemetry`. |
| `PROP-FOCUS-MUX-01` | `safe_input_actuator.rs`, `deck_pipe_server.rs` | `FocusOwner` / `SavedHumanContext` / `FocusMuxConfig` preemptive burst multiplexer + proxy passthrough. |
| `PROP-LATENCY-FASTPATH-01` | `client_probe.rs`, `winrt_ocr.rs`, `wgc_capture.rs`, `wasm_adapter.rs`, `mpck_tools.rs`, `operation_scheduler.rs`, `safe_input_actuator.rs`, `deck_pipe_server.rs` | **Built offline (2026-12-07):** `(pid, creation_ft, path, size, mtime)` `.exe` SHA-256 cache, `< 10 us` `has_ocr_candidate_ink` pre-gate + thread-local `OcrEngine`, persistent D3D11 staging texture + `Arc<WgcFrame>`, SHA-256 `wasmtime::Module` cache, `seq_highwater.txt` lightweight tick journal (zero `sync_all()` / `tick-<N>` dir churn), persistent multi-request duplex pipe sessions + host clock propagation, in-memory `cached_pack`, and interruptible `hold_ms` (`75 ms` `MoveForward`) + 60s focus wait / 3s countdown. |

#### `PROP-LATENCY-FASTPATH-01` — Photon-to-Actuation hot-path latency audit & 5-stage runtime elimination (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/dispatch_supervisor.rs`) + control (`crates/maelstrom-platform/src/{client_probe.rs, winrt_ocr.rs, wgc_capture.rs, wasm_adapter.rs, mpck_tools.rs, operation_scheduler.rs, safe_input_actuator.rs, deck_pipe_server.rs}`).
- Intent: Eliminate synchronous multi-tens-of-milliseconds stalls on the 60 Hz capture -> perception -> WASM -> IPC -> actuation path without adding dependencies or relaxing fail-closed safety:
  1. Cache verified `.exe` SHA-256 by `(pid, lpCreationTime, path, file_size, last_write_time)` (`client_probe.rs`), invalidating immediately on PID recycling or binary patch (`80-350 ms` -> `< 30 us`).
  2. Add `< 10 us` pure-Rust `has_ocr_candidate_ink` contrast pre-gate + thread-local `OcrEngine` (`winrt_ocr.rs`).
  3. Reuse persistent D3D11 CPU-staging textures across matching-dimension frames and share frames via `Arc<WgcFrame>` (`wgc_capture.rs`, saving `14.13 MB` `Vec<u8>` clone per 1440p frame).
  4. Cache compiled `wasmtime::Module`s by SHA-256 (`wasm_adapter.rs`, `mpck_tools.rs`) so `.mpck` WASM sidecars avoid per-tick Cranelift JIT recompilation (`5-40 ms` -> `< 150 us`).
  5. Replace `3x sync_all()` + `operations/tick-<N>/` directory creation per `run_bounded_tick` with `record_lightweight_tick` (`operations/seq_highwater.txt`), cache `(AdapterManifest, hud-calib.json)` in memory on `RustJobDeckHost`, serve persistent multi-request framed duplex named-pipe sessions (`serve_persistent_named_pipe_session_until`) with `effective_host_ms` propagation, and add interruptible `hold_ms` key-dwell (`75 ms` default for live `MoveForward`) + soft-coded 60s wait-for-focus / 3s quiet countdown.
- Evidence gate: Unit tests across `dispatch_supervisor`, `client_probe`, `winrt_ocr`, `wasm_adapter`, `safe_input_actuator`, and `deck_pipe_server` (`persistent_named_pipe_loop_serves_multi_request_session_and_propagates_host_clock`) + `cargo xtask check`.
- Duplication: Zero new crates; hardens existing `PROP-ATTACH-01`, `PROP-SENSOR-DEFAULT-01`, `PROP-PLUGIN-WASM-01`, `PROP-M2M-BUS-01`, and `PROP-ACTUATION-01` hot paths.
- Status: built offline (live `L2 Play` displacement verification open).

> **Proposal Gate Note (Updated 2026-12-08 by Owner Direction at HEAD `dac1749c`):** The 2026-12-07 speculative freeze was lifted solely to record the unified **Host-Only Live Calibration (`P-48`), Zero-Prior 5-Stage `OnboardingFSM` Commissioning, `SQVS` Verification Spec, Default Gamer Cognitive Map, and Quotiented Markov Troubleshooter (`QAM-Graph`)** specifications and full-ledger build sequence below. No standalone trainer scripts (`examples/*.rs`) or duplicate `contracts` crates may be added; all new implementation lands inside the existing 8-crate workspace and executes live strictly through `RustJobDeckHost`.

---

## 2026-12-08 Session Harvest — Host-Only Calibration Runner (`P-48`), 5-Stage Autonomous Commissioning (`OnboardingFSM`), `SQVS` Qualification Spec, Default Gamer Brain, & Quotiented Markov Troubleshooter (HEAD `dac1749c`)

Snapshot append at HEAD `dac1749c` (2026-12-08). Integrates the owner-approved `OnboardPermissionMode::Calibrate` tier and `RETIRING_ACTUATING_EXAMPLES` GlassBox gate (`dac1749c`, `PIPELINE.md` `P-48`), Claude's offline learned font/pace/look-step-assess modules (`00014bb1`: `position_hud.rs`, `human_pace.rs`, `nav_controller.rs`), and the unified self-calibration, qualification, and predictive troubleshooting architecture.

### Architectural Grounding & Hard `AGENTS.md` Boundary Rules
1. **No Duplicate `contracts` Crate:** `crates/maelstrom-core` (`#![forbid(unsafe_code)]`, `profile = "kernel"`) *is* Maelstrom's zero-unsafe contracts/kernel crate. All pure state machines, ASTs, cognitive scratchpads, and fixed-arena Markov structures live in `maelstrom-core`.
2. **Host-Only Live Execution (`P-48`):** Live testing, motor calibration, menu traversal, and gameplay training execute exclusively inside `RustJobDeckHost` (`deck_pipe_server.rs`) — never in one-off `examples/*.rs` binaries (`crates/xtask/src/glassbox.rs::RETIRING_ACTUATING_EXAMPLES` may only shrink from `9 -> 0`).
3. **Read/Adapt-First Settings Policy (Stage 2 Constraint):** Installed game files (`.ini`, `.cfg`, archives) are strictly **read-only**, and silent mutation of user game settings (volume, keybinds, graphics) is prohibited per `AGENTS.md`. Maelstrom measures actual rendered GUI scale (`hud_scale.rs`), sensitivity, and keybinds passively first, surfacing an explicit operator-confirmed harmonization card only if Exclusive Fullscreen physically blocks WGC capture.
4. **Ask-Before-Moving Default (Stage 3 Constraint):** Stages 0–2 execute passively under `OnboardPermissionMode::Observe` (`0` OS input). Stage 3 somatic impulses require `EmbodiedAvatar` spawn confirmation (`cursor_locked && ThreatPressure ~ 0`) **plus** an explicit `OnboardPermissionMode::Calibrate` grant (1-click Studio prompt or `--mode Calibrate`, with opt-in `auto_calibrate_on_spawn` reserved for pre-authorized single-player sandboxes).

### Extracted Proposals (2026-12-08)

#### `PROP-HOST-CALIBRATION-RUNNER-01` — `P-48` host-native closed-loop `run-card` / `run-curriculum` runner, reusable visual/spatial graders, and side-door trainer retirement (`built offline`)
- Layer: control (`crates/maelstrom-platform/src/{deck_pipe_server.rs, leaf_executor.rs, runner_main.rs, mcp_host.rs}`) + reflex graders (`crates/maelstrom-reflex/src/{flow_kinematics.rs, menu_controls.rs}`) + gate (`crates/xtask/src/glassbox.rs`). Coordinate with `PIPELINE.md` `P-48` before touching `nav_controller.rs` or `position_hud.rs`.
- Intent:
  - **Close the `deck_pipe_server.rs` `leaf-execute-sequence` Gap:** Replace hardcoded `postcondition: None` and `&empty_facts` with host-native closed-loop execution verbs (`"run-card"` for `Play`/`Calibrate` single-card or deck steps, and `"run-curriculum"` reading declarative `games/<slug>/curriculum.json` stages):
    `grab_fresh_frame_with_timeout (Before) -> HUD Scale & Phase Precondition -> OnboardPermissionMode::may_dispatch Gate -> Lease-Guarded Actuation (hold_ms / relative look / verified client click) -> Human-Pace Settle -> grab_fresh_frame_with_timeout (After) -> Built-in Engine Grader -> cleanup-verify -> Fault Recovery Card -> CalibrationTally + Teach-Schema Episode & ReplayIndexStore Receipt`.
  - **Autonomous Graduation & Stall Repro Loop:** Under `OnboardPermissionMode::Calibrate`, `CalibrationTally` (`PROMOTE_AFTER_PASSES = 3` consecutive clean passes with zero fault recovery) emits an `AuditChainRecord`-stamped `CandidatePatchSet` promoting `Provisional`/`Candidate -> Verified` and writing calibrated motor constants; `5` consecutive trial failures trigger a `Stall`, exporting the before/during/after frames + inputs into `ReplayIndexStore` for offline `--replay-recording` diagnosis without blind retry spam.
  - **Reusable Pack-Callable Engine Graders (Lifted Out of `examples/`):**
    1. `phase_correlation_shift` (2D center-band sub-window shift & return-to-origin residual for camera `rad_per_px` calibration).
    2. `radial_zoom_expansion` & `optical_flow_parallax` (Focus-of-Expansion looming/contraction $\nabla \cdot \vec{V}$ for `MoveForward`/`MoveBackward` and sky-vs-ground horizontal shear $\partial v_x / \partial y$ separating `FpsStrafe` from `TankTurn`).
    3. `drop_ahead_cliff_check` (downward pitch check + `Sneak` edge guard before translation steps, complementing `position_hud.rs` Y-drop detection).
    4. `live_ui_menu_traverse` (wires `visual_invariant::long_exposure`, `menu_controls::light_control_faces`, `ocr_words::recognize_lines_tiled`, and `GetClientRect` frame-to-client offset into `RustJobDeckHost`'s `"ui-menu-traverse"` / `MenuGraphSpec` executor).
  - **Explicit Manual Override Separation:** Keep a single `--override-action` / `"override-actuate"` debug surface routed through the resident `--serve-pipe` lease owner and stamped `"provenance": "manual_override"` so operator pokes never count toward `CalibrationTally` graduation.
  - **Drain `RETIRING_ACTUATING_EXAMPLES` (`9 -> 0`):** Port `mc_train.rs`, `menu_hop.rs`, `key_probe.rs`, `exposure_experiment.rs`, `hud_phase_probe.rs`, `invariant_probe.rs`, `settings_controls.rs`, `settings_vlm.rs`, and `signal_arena_qualification.rs` into host cards/probes and delete them alongside their entries in `crates/xtask/src/glassbox.rs`.
- Evidence gate: Offline unit + mock-frame closed-loop host tests proving `3`-pass `Candidate -> Verified` promotion, `5`-fail `Stall` bundle export, stale-frame rejection (`grab_fresh_frame_with_timeout`), and `RETIRING_ACTUATING_EXAMPLES` count monotonically shrinking in `cargo xtask verify-glassbox`.
- Duplication: Executes `PIPELINE.md` `P-48`; extends `PROP-ACTUATION-01`, `PROP-ONBOARD-ATTACH-01`, and `PROP-UI-TX-01`. Zero new crates.
- Status: built offline (`flow_kinematics.rs`, `calibration_runner.rs`, `games/minecraft/curriculum.json`, and `"run-card"` / `"run-curriculum"` / `"override-actuate"` / `"resolve-menu-label"` / `"menu-hop"` / `"probe-hud-phase"` / `"probe-visual-invariant"` / `"probe-key-encoding"` in `deck_pipe_server.rs`; 6 unclaimed `examples/*.rs` retired into host shrinking `RETIRING_ACTUATING_EXAMPLES` `9 -> 3`, with the remaining 3 `codex`-claimed examples awaiting claim handback).

#### `PROP-AUTONOMOUS-COMMISSIONING-01` — 5-stage zero-prior `OnboardingFSM`, anti-cheat detent clamp, active-motion HUD discovery, Auto-Font-Atlas, & somatic "Baby Deer" self-calibration (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{engine_profiler.rs, onboard_packet.rs, native_lexicon.rs}`) + reflex (`crates/maelstrom-reflex/src/flow_kinematics.rs`) + control (`crates/maelstrom-platform/src/{client_probe.rs, hud_discovery.rs, font_bootstrap.rs, autocalibrate.rs, deck_pipe_server.rs}`).
- Intent: Enable Maelstrom to self-discover, test, and calibrate camera/mouse physics, HUD layout, custom fonts, safe menu graphs, keymappings, and local spatial awareness on an unprimed executable (`HWND`/PID) without requiring a human or external LLM to pre-author `manifest.json`, `hud-calib.json`, `position-font.json`, or `menu-graph.json`:
  - **Stage 0 — Cold-Disk Recon (`ColdDiskRecon`, `0` input):** Read-only scan of executable imports, install folder, `%APPDATA%`/`%LOCALAPPDATA%`/`Saved Games`, and archive headers. Detects kernel/client anti-cheat signatures (`EasyAntiCheat`, `BattlEye`, `vgk`, `RICOCHET`) and **hard-clamps `max_allowed_detent = 0` (`OffSurfaceOnly`)** prior to any `OpenProcess` memory handle (`SQVS Gate A4`). Harvests `.ini`/`.cfg`/`options.txt` into `TrustLevel::ExternalPrior` keybind/FOV/sensitivity hypotheses (`keybind_import.rs`) and indexes readable static `.wad`/`.nav`/localization tables.
  - **Stage 1 — OS Envelope, Capture & Actuation Handshake (`EnvelopeHandshake`):** Verifies UIPI elevation & borderless-vs-exclusive geometry (`win_edge_guards.rs`), locks WGC capture (`WDA_EXCLUDEFROMCAPTURE` on Maelstrom glass) with frame-pacing variance check, measures isolated per-process WASAPI noise floor (`dBFS`), classifies Win32 cursor-lock state (`DiegeticInterface` unlocked cursor vs `EmbodiedAvatar` hidden/clipped cursor), and probes accepted actuation channel (`SendInputScanCodeBackend` vs `BackgroundWindowMsg`).
  - **Stage 2 — Read/Adapt-First Surface, Font & Menu Discovery (`PassiveSurfaceDiscovery`):**
    - *Auto-Font-Atlas Bootstrapper (`font_bootstrap.rs`):* Detects pixel/UI font drop-shadow offset & native pixel scale $S$ via edge autocorrelation, clusters connected-component character bitmasks (`16×16` `GlyphCluster`s), and cross-labels clusters whenever `4x` nearest-neighbor upscaled shadow-stripped words decode cleanly in `ocr_words.rs` — persisting `font-atlas.bin` for `< 50 us` bitmask reading of digits/HUD text (generalizing `position_hud.rs` across arbitrary games).
    - *Hover-First Affordance & Safe Menu Graph (`MenuGraphSpec`):* Under `Calibrate`, sweeps cursor hover (`0` clicks) across `menu_controls.rs` faces to confirm interactive highlight response, quarantines universal destructive/prohibited labels (`Delete`, `Reset`, `Overwrite`, `Buy`, `Store`, `Shop`, `Realms`, `Server`, `Multiplayer`, `Account`, `Volume`, `Controls`, `Quit`) as `keep_out: true`, and maps reversible 1-hop `Open -> Esc/Back -> Verify Parent Hash` transitions.
  - **Stage 3 — Spawn Detection & Somatic "Baby Deer" Calibration (`SomaticCalibration` under `Calibrate`):**
    - *Stepped Camera Impulse + Active HUD Segmentation (`hud_discovery.rs`):* Fires symmetric stepped gaze impulses (`+10, +25, +50, -85` counts; testing free-look first, then RMB-orbit / MMB-pan if free-look yields zero world flow) to solve `ControlTopology` (`FirstOrThirdPersonGazeLock | RmbOrbit | IsometricClickToMove | TankTurnKeyboard | TwoDimensionalSideOrTop | PureCursorInterface`), `rad_per_mouse_count_x/y`, `invert_y`, and `camera_smoothing_lag_ms`. Simultaneously thresholds **zero-motion screen pixels ($|\vec{v}(x,y)| \approx 0$) against the moving 3D optical-flow background** to auto-extract and classify `Hotbar` (1D periodic slot autocorrelation), `VitalGauge`s (high-chroma bars/icon rows), `Minimap` (static frame + rotating interior), and `Toast` bands without manual ROI coordinates.
    - *Box-Step Locomotion & Keymap Signature Matrix:* After downward-pitch ground continuity verification, runs paired reversible pulses (`Fwd/Back`, `Left/Right`, `Jump`, `Crouch`, `Slot 1..N`, `Modal Toggle`), matching unique vector-field signatures (FoE divergence $\nabla \cdot \vec{V}$, sky-vs-ground vertical parallax $\partial v_x / \partial y$, ballistic vertical parabola vs step-hold offset, slot highlight shift) and sweeping tap dwell (`16..120 ms`) to lock `min_reliable_tap_ms`, `accel_time_to_max_ms`, and `stopping_slip_ratio` into `SelfCalibratedKinematics`.
  - **Stages 4 & 5 — Zero-to-SLAM Spatial Awareness & Tethered Self-Play (`SpatialSelfPlay` -> `CommissionedReady`):** Fuses outgoing motor efference copy (`Synthetic IMU`) with optical-flow divergence in an EKF pose/breadcrumb graph at `Detent 0` (marking `movement_impeded` collision walls and loop-closure landmarks, or locking onto Marionette XYZ / `.nav` at `Detent >= 1` while training surface depth estimators in parallel), then executes figure-8 steering calibration and safe interactable discovery inside `tether_radius_m`.
- Evidence gate: Synthetic + recorded BGRA sequence tests proving (1) anti-cheat module list clamps `Detent 0`, (2) camera pan separates zero-motion HUD widgets from moving world scenery, (3) FoE divergence + vertical parallax distinguish `MoveForward`, `MoveBackward`, `FpsStrafe`, and `TankTurn` without memory reads, and (4) Auto-Font-Atlas achieves `0` false-positive digit reads after word cross-labeling.
- Duplication: Extends `PROP-ENGINE-AUTOPROFILER-01`, `PROP-ONBOARD-ATTACH-01`, `PROP-HOST-CALIBRATION-RUNNER-01`, and `PROP-DRIVE-01`. Zero new crates.
- Status: built offline (`OnboardingFsm` + `detect_anticheat_and_clamp_detent` in `engine_profiler.rs`, `hud_discovery.rs`, `font_bootstrap.rs`, `autocalibrate.rs`, and `"autocalibrate-step"` in `deck_pipe_server.rs`; live `Calibrate` target commissioning open).

#### `PROP-GAMER-MARKOV-BRAIN-01` — "Default Gamer" cognitive funnel (`GamerFocusScratchpad`, universal `TimeToFailure`, `EntityHabitCache`, `InputBufferPhaser`) and fixed-arena Quotiented Action-Conditioned Markov Troubleshooter (`QAM-Graph`) (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{gamer_cognition.rs, markov_troubleshooter.rs, predictive_rollout.rs, ternary_hdc.rs, ladder_logic.rs}`).
- Intent: Pair Maelstrom's sub-millisecond sensing with veteran gamer prioritization and deterministic industrial predictive-maintenance math in pure `#![forbid(unsafe_code)]`, zero-per-tick-heap Rust:
  - **Default Gamer Cognitive Funnel (`gamer_cognition.rs`):**
    1. *7-Slot Working Memory Bottleneck (`GamerFocusScratchpad`):* Ranks ECS/surface observations into at most 7 active chunks (`LethalInterlock`, `ActiveThreat`, `CurrentSubGoal`, `LimitingResource`, `BailoutAnchor`, `ActiveAffordance`, `HeldRegister`), preventing 500-entity evaluation thrash.
    2. *Universal Homeostatic `TimeToFailure` (`TTF` vs `TTR` Triage):* Normalizes survival pressure across genres (`HP / incoming_dps`, `mana_tts`, `(20 - stack_height) / gravity` in *Tetris*, `cash / max_rent` in *Monopoly*) into 4 preemption tiers (`0: LethalInterlock`, `1: Attrition`, `2: PositionalTrap`, `3: GreedWindow`) feeding `ValenceState.pain_level` (`PROP-VALENCE-GOVERNOR-01`).
    3. *3-Beat Telegraph & Opponent Habit Tracker (`EntityHabitCache`):* Tracks `Startup (Telegraph) -> Active (Hitbox) -> Recovery (Punish)` frame cadences and opponent transition frequencies live mid-session.
    4. *Finesse Input-Buffer Phaser (`InputBufferPhaser`):* Decouples frame-1 telegraph detection from engine input-buffer window scheduling (`50–100 ms` pre-recovery queue shaped by `human_pace.rs` / `DigitalTwinProfile`).
  - **Quotiented Action-Conditioned Multi-Scale Markov Troubleshooter (`markov_troubleshooter.rs`):**
    1. *State Quotienting (`CanonicalStateKey(u64)`):* Packs multi-radix quantized vital bands (`{-1, 0, +1}`), 8-octant polar threat bearing, slip/efference-discrepancy flags, and `GamerFocusScratchpad` latch bits into a 64-bit trouble signature (collapsing billions of raw frames into `~2,000` canonical states).
    2. *Fixed-Arena 24-Byte `MarkovTroubleEdge` & Live $O(1)$ Updates:* Stores `(from_state, affordance_id, to_state, obs_count, mean_ticks, immediate_pain_q16, immediate_award_q16)` in a flat pre-allocated arena (`0` heap allocations on `/// hot_path`). Updates integer Dirichlet/EMA counters on every `ConfirmCheck`, applies bit-shift decay (`count -= count >> 7`) on prediction-surprise spikes (boss phase shifts), and splits bimodal edges into 2nd-order history contexts $(S_{t-1}, a_{t-1}, S_t)$ only where outcomes diverge.
    3. *`TernaryHv10k` Cold-Start Priors (`N == 0`):* Seeds unvisited edge Dirichlet priors ($\alpha$) locally via `OnlineTernarySom` / `TernaryHv10k` structural similarity (`ternary_hdc.rs`), optionally enriched off-thread by local/LAN MoE workers (`PROP-STUDIO-STEWARD-01`).
    4. *Sub-Millisecond Backward Absorbing-Fault Propagation ($H(S)$) & `PredictiveVetoGate`:* Treats terminal failures (`Death`, `TopOut`, `Bankrupt`, `HardStall`) and sub-goals (`RoomCleared`, `LineCleared`, `StageUp`) as absorbing states, running Bellman backward dynamic programming over the active local horizon in `< 1 ms`:
       $$H(S) = \min_{a \in \text{Legal}(S)} \left[ \text{ImmediatePain}(S, a) + \gamma \sum_{S'} P(S' \mid S, a) \cdot H(S') \right]$$
       Emits `TroubleshootingVerdict` (`recommended_affordance`, `vetoed_greedy_affordance`, `avoided_fault_state`, `confidence_q16`) to veto multi-step traps (e.g. greedy cast -> animation lock -> lethal hit) 3–5 transitions upstream, render inspectable 4-node causal fault chains in Studio's Think-Space, and crystallize low-entropy `obs_count >= 20` chains into deterministic `LadderRung`s.
- Evidence gate: `/// hot_path` zero-alloc check + property/unit tests across 3 genres: (1) 3D animation-lock ambush veto 3 steps early, (2) *W101*/stochastic `ENV_STOCHASTIC_TICK` mana/shield chain survival, and (3) 2D stack-height absorbing-fault avoidance + bimodal 2nd-order context split.
- Duplication: Complements `predictive_rollout.rs` (continuous 3D geometry) with discrete/hybrid causal chains; composes directly with `ternary_hdc.rs`, `PROP-VALENCE-GOVERNOR-01`, `PROP-EGOCENTRIC-UMWELT-01`, and `PROP-METABOLIC-REFINERY-01`. Zero new crates.
- Status: built offline (`gamer_cognition.rs`, `markov_troubleshooter.rs`, online transition learning in `handle_run_card_trial`, and `"markov-troubleshoot-eval"` in `deck_pipe_server.rs`).

#### `PROP-SQVS-QUALIFICATION-01` — System Qualification & Verification Specification (`docs/SQVS.md`), `Gates A–F` executable matrix, & `SQCF` per-workspace commissioning record (`built offline`)
- Layer: governance & assurance (`docs/SQVS.md`, `crates/xtask/src/`, `crates/maelstrom-platform/src/soak_harness.rs`, `docs/coordination/LIVE_QUALIFICATION_RECORD.md`).
- Intent: Establish `docs/SQVS.md` as the authoritative end-to-end engineering qualification contract across **Player Emulation** (`EmbodiedAvatar` / `DiegeticInterface`) and **Desktop Use** (`DesktopMetaSpace`), binding every checkbox to an automated test, `xtask` gate, or signed `.mpck`/pipe receipt:
  - **Gate A (`A1–A6` OS Envelope & Safety Interlocks):** Single `UserInputLease`, `< 32 ms` `F12`/`Escape` hardware teardown, `MarionetteDetent == 0` zero-`OpenProcess` capability enforcement, Stage-0 anti-cheat detent clamp, `WDA_EXCLUDEFROMCAPTURE` + client-rect cursor clip, and `LocalOnly` egress air-gap + `sfw_strict` media redaction.
  - **Gate B (`B1–B5` Autonomous Onboarding & Self-Calibration):** Cold-disk `ExternalPrior` priming, read/adapt-first surface & font bootstrap, `DesktopMetaSpace <-> DiegeticInterface <-> EmbodiedAvatar` transition hysteresis, `~8–10 s` somatic `SelfCalibratedKinematics` convergence, and EKF/Marionette breadcrumb pose graph.
  - **Gate C (`C1–C5` Multi-Modal Perception & Egocentric Grounding):** Monotonic `tick_id` sync, QoS LOD throttling (`60 Hz` vitals/delta vs low-rate OCR), live `Detent 2 -> Detent 0` sensor dropout continuity, triad UI anchor self-healing, and Phantom Retina `MultiRadixStateFrame` reconstruction check.
  - **Gate D (`D1–D5` Dual-Mode Logic, Governor & Actuation):** `Simple <-> PLC` AST `proptest` equivalence + `ArcSwap` hot-reload, hysteresis/commitment anti-thrash, `< 5 ms` `FocusMux` human HID preemption, `ValenceState` next-tick caution shift, and efference-copy `agency_discrepancy` snag escalation.
  - **Gate E (`E1–E4` Digital Twin Fidelity & Persona Masking) & Gate F (`F1–F5` Reentrant Rollouts, Think-Space, GBNF/`RefusalTrap`, Fractional Refinery GC, & Replay Scorecard CI Promotion).**
  - **Standardized `SQCF-<SLUG>-<DATE>` Commissioning Sheet & 6-Domain Risk Matrix:** Machine-parsable commissioning record emitted when `OnboardingFSM` + live qualification complete (`EDIT/CO-PILOT ONLY | SHADOW/CANARY APPROVED | PRODUCTION QUALIFIED`).
- Evidence gate: `cargo xtask check` validates `docs/SQVS.md` gate links against real test/xtask targets; zero manual-only unbacked claims.
- Duplication: Unifies `PIPELINE.md`, `LIVE_QUALIFICATION_RECORD.md`, `ROADMAP.md` §3, and `replay_scorecard.rs` into one formal qualification standard.
- Status: built offline (`docs/SQVS.md`, `generate_sqcf_markdown` in `autocalibrate.rs`, and `"sqcf-generate"` in `deck_pipe_server.rs`).

#### `PROP-WASD-SIGMADELTA-01` — Continuous 2D H-Bridge `WASD` Sigma-Delta ($\Sigma\Delta$) Vector-to-Digital Modulator, Gaze-Coupled Kinetic Arbiter, & View-C Directional Slip Pre-Warper (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/wasd_modulator.rs`, composing with `engine_profiler.rs`, `digital_twin.rs`, `locomotion_streamer.rs`, and `focus_mux.rs`) + control (`crates/maelstrom-platform/src/{safe_input_actuator.rs, deck_pipe_server.rs}`).
- Intent: Disconnect cards, Pure-Pursuit splines, and VLA/SSM steering heads from discrete `Key::W`/`Key::D` codes by treating `WASD` as a 4-channel H-Bridge motor driver driven by a key-agnostic continuous 2D intent vector [`PlanarMoveIntent`] (`(strafe_x_q15, forward_y_q15) in [-32767, +32767]^2` + `PaceGear::{Creep, Normal, Sprint}`):
  1. **Octant Primary-Carrier + Pulsed-Secondary Projection & $1/\sqrt{2}$ Compensation:** Decomposes any compass heading into a solid `1.0` carrier axis (when $|v| \ge 97\%$, e.g. `W` held continuously during an NNE $22.5^\circ$ run) plus a secondary duty ratio $D_{\text{sec}} = M \cdot \tan(\theta_{\text{octant}})$, with exact geometric pre-compensation $d_{\text{comp}} = \frac{\sqrt{2} d}{1 + (\sqrt{2} - 1)d}$ ($0.4142 \to 0.5000$ at $22.5^\circ$) for engines that normalize diagonal `W+D` velocity by $1/\sqrt{2}$.
  2. **Zero-Allocation 1st-Order $\Sigma\Delta$ Modulator (`WasdSigmaDeltaModulator`, `/// hot_path`):** Replaces robotic fixed-period PWM with an integer `Q0.15` phase-error accumulator, borrowing credit across ticks to enforce Stage-3 / Digital-Twin `min_dwell_down_ticks` (`50–83 ms` @ 60 Hz) and `min_dwell_up_ticks` (`33–66 ms`), injecting bounded zero-mean Twin timing dither (`dither_q15`), enforcing clean SOCD opposite-key clearing (`KeyUp` always precedes opposing `KeyDown`), and releasing all held cardinals immediately on `.reset()` / deadzone / pause / `F12`.
  3. **Topology-Aware Gaze + Strafe Split (`split_heading_for_topology`) & Backend Portability:** Under `ControlTopology::FirstOrThirdPersonGazeLock` (free-look locomotion), routes heading error $|\Delta\psi|$ outside the foveal deadband into smooth mouse yaw (`gaze_yaw_delta_rad`) while `WASD` handles forward drive + fine lateral corridor centering; under target-locked combat kiting or fixed/isometric cameras, locks `gaze_yaw_delta_rad = 0` and synthesizes the full 2D vector via `WASD` $\Sigma\Delta$ feathering. Under `ActuationChannel::VirtualGamepadViGEm`, passes `(strafe_x_q15, forward_y_q15)` directly to the virtual left thumbstick with zero quantization loss.
  4. **Closed-Loop View-C Directional Bias Pre-Warper (`DirectionalBiasTable`):** Fixed `[u16; 24]` (`8 octants × 3 speed bands`, `Q2.14`) secondary-duty multiplier table that nudges online (`nudge_from_understeer`) whenever proprioceptive/optical-flow travel heading lags (high rest inertia) or leads (low-friction ice/mount slip) the desired vector.
- Evidence gate: `/// hot_path` zero-alloc/zero-unwrap verification + deterministic 240-tick NNE ($22.5^\circ$) macroscopic duty (`W = 100%`, `D ≈ 0.414` uncompensated / `~0.47` $1/\sqrt{2}$-compensated), `min_dwell_down_ticks` pulse-floor enforcement, SOCD `KeyUp`-before-`KeyDown` reversal ordering, free-look vs. combat-locked topology split, View-C slip convergence, and `RustJobDeckHost` `"wasd-modulate-step"` + emergency `.reset()` integration tests.
- Duplication: Complements `locomotion_streamer.rs` (discrete timed pulses) and `PROP-LOOK-01` (relative mouse delta) under the single `FailSafeInputActuator` / `UserInputLease`; zero new Cargo dependencies.
- Status: built offline (`wasd_modulator.rs`, `dispatch_wasd_chord_edges_with_lease` in `safe_input_actuator.rs`, and `"wasd-modulate-step"` in `deck_pipe_server.rs`; live `Calibrate`/`Play` trajectory tracking open).

#### `PROP-EXECUTIVE-CONSOLIDATION-01` — Single Executive Operating-State Loop (`ExecutiveFrame`, `ExecutionRequest`/`ExecutionResult`), Target-Scoped Epoch Fence, `PreservationPolicy`, & Held-Out ML Corpus Gate (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/executive_state.rs`, composing `operation_envelope.rs`, `universal_goal.rs`, `intelligence_ladder.rs`, `gamer_cognition.rs`, `markov_troubleshooter.rs`, and `wasd_modulator.rs`) + control (`crates/maelstrom-platform/src/deck_pipe_server.rs`). Responds directly to `docs/coordination/results/EXECUTIVE_STATE_AND_ML_AUDIT_20261208.md` (`cf6ee4e2`).
- Intent: **Stop proliferating fragmented action entry points** and bind existing cognitive, calibration, and safety modules behind **one** authoritative executive state loop (`Observe -> Normalize -> Cognize -> Plan -> Gate -> Actuate -> Verify -> Record`):
  1. **One Contract (`ExecutionRequest -> HostExecutive::step -> ExecutionResult`):** Wraps `OperationEnvelopeV1` + `CapabilityVerb` (`12` frozen verbs) + `OnboardPermissionMode` (`Observe | Calibrate | Play`) + `ExactIdentityRef` + `SomaticControlFrame` + `FactPrecondition` pre/postconditions; legacy commands (`run-card`, `run-curriculum`, `actuate-manifest-action`, `leaf-execute-sequence`, `wasd-modulate-step`) act as translators feeding one `HostExecutive` state spine (`"executive-frame"` Observe snapshot and `"executive-step"` canonical router; remaining `3` `codex`-claimed `RETIRING_ACTUATING_EXAMPLES` drain to `0` upon claim handback).
  2. **Target-Scoped Context Epoch Fence (`TargetContextFence`):** Stamps every `TargetScopedFact` with `(target_id, workspace_id, target_epoch, capture_qpc_us, pipeline_age_us, source, confidence_permille, qualified)`, bumping `target_epoch` and purging prior facts on any `A -> B -> A` workspace/HWND switch (`MIXED-TARGET-CONTEXT` elimination).
  3. **Character Caretaker (`PreservationPolicy`):** Enforces exact character identity on mutating verbs, currency reserve floors, save/recovery anchors, explicit opt-in gates for snack feeding / client restart / vendor spend, and unconditional `keep_out` vetoes (Crown Shop, Delete, Realms, Volume).
  4. **ML Unlock via Held-Out Corpora (`TrainingCorpusManifest`):** Enforces 64-hex `source_sha256`, pinned non-`auto` `game_build_fingerprint`, viewport/DPI/UI-scale metadata, non-empty disjoint calibration vs. held-out episode splits, and held-out `replay_scorecard` pass before issuing `CompiledIntelligencePromotion` (`Tier 2..4 -> Tier 0`). External weights/crates remain gated behind 4-vector rubric admission.
- Evidence gate: `A -> B -> A` target-switch epoch fence unit + host pipe tests (`executive-frame` / `executive-step`), `PreservationPolicy` Crown-Shop/identity veto tests, mutating-verb `outcome_verified == false` without post-observation proof, and `TrainingCorpusManifest` downward-compile holdout gate test.
- Duplication: Unifies `PROP-FNREQ-01`, `PROP-UNIVERSAL-GOAL-01`, `PROP-ORGANELLE-01`, and `PROP-HOST-CALIBRATION-RUNNER-01` without adding a second scheduler or second lease.
- Status: built offline (`executive_state.rs` + `"executive-frame"` / `"executive-step"` in `deck_pipe_server.rs`; live `A -> B -> A` target-switch & corpus soak open).

#### `PROP-WIN11-COMMISSIONING-SAFEGUARDS-01` — 8 Windows 11 Hardware, Color-Space, Process-Triad, Secret-Split, & FourCC `.mpck` Commissioning Safeguards (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{wasd_modulator.rs, executive_state.rs}`) + control (`crates/maelstrom-platform/src/{win_edge_guards.rs, safe_input_actuator.rs, wasapi_loopback.rs}`).
- Intent: De-duplicate and close the 8 low-level Windows 11 multi-hour commissioning traps inside the existing 8-crate workspace (`0` new crates):
  1. **Physical Set-1 Scan Codes & 128-Bit Stuck-Modifier Ledger (`SyntheticScanCodeLedger128`):** Pairs `SendInputScanCodeBackend` (`KEYEVENTF_SCANCODE`) with a zero-heap `[u64; 2]` physical scan-code bitmask (`0x11` W, `0x2A` LShift, `0x1D` LCtrl, `0x38` LAlt) that drains modifiers *first* on focus yield / `F12` abort to eliminate "Alt-Tab modifier ghosting."
  2. **Win11 `EcoQoS` Opt-Out & High-Res Waitable Timer (`configure_realtime_host_qos`):** Calls `SetProcessInformation(ProcessPowerThrottling)` with `PROCESS_POWER_THROTTLING_EXECUTION_SPEED` cleared (`StateMask = 0`) and probes `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` in `win_edge_guards.rs` to prevent `15.6–32 ms` E-core timer coalescing.
  3. **SDR-White-Scaled Reinhard HDR-to-sRGB Roll-Off (`tonemap_fp16_scrgb_reinhard_to_bgra8`):** Extends `win_edge_guards.rs`'s `FP16` scRGB tonemapper with Windows SDR-white-nit scaling (`80.0 / sdr_white_nits`) + smooth Reinhard shoulder roll-off above `0.85` so `160..600` nit Auto-HDR glowing UI text retains OCR contrast instead of flat-clipping to `(255, 255, 255)` (GPU `wgpu` compute shader pre-pass remains optional future control-ring optimization).
  4. **Process-Tree Launcher-to-Child Triad Quarantine (`ProcessTriadTracker`):** Anchors attachment to `(expected_game_exe_sha256, expected_window_class)` across launcher->child PID handoffs and quarantines actuation immediately on child exit or crash-reporter dialog spawn (composing with `session_lifecycle.rs` Win32 `JobObject`).
  5. **Declarative Vault vs. Local Secret Indirection (`validate_portable_spec_no_secrets`):** Rejects raw API keys, bearer tokens, passwords, and Discord/Slack webhook URLs in portable specs in favor of `Secret::<Name>` references (composing with `repro_bundle::redact_sensitive_text`).
  6. **20-Byte Chunked FourCC + IEEE CRC32 Header (`ChunkedFourCcHeader`):** Frames versioned `.mpck`/`.si` binary chunks (`"MPCK" | chunk_fourcc | schema_version | flags | payload_len | crc32`) for lazy `From<V1>` forward migration.
  7. **Process-Tree Isolated WASAPI Loopback:** *Already built* in `wasapi_loopback.rs` (`AUDCLNT_PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`, `PID == 0` rejected) — recorded as satisfied baseline; do not duplicate.
  8. **Platform-Neutral `SomaticBodyHal` Trait (`wasd_modulator.rs`):** Pure `no_std`-compatible trait boundary isolating Win32 actuation so Linux `uinput`, headless `1000 Hz` `libretro` cores, or `MAVLink` robotics can plug underneath unchanged cognitive modules.
- Evidence gate: Modifier-first scan-code drain test, `200 nit vs 480 nit` Reinhard HDR contrast-preservation test, Win11 `EcoQoS` / high-res waitable timer test, `ChunkedFourCcHeader` CRC32 tamper test, and portable secret-scanner test.
- Duplication: Extends `win_edge_guards.rs`, `safe_input_actuator.rs`, `wasd_modulator.rs`, and `executive_state.rs`; reuses `wasapi_loopback.rs` and `repro_bundle.rs`.
- Status: built offline.

#### `PROP-LONGRUN-RESILIENCE-01` — 8 Multi-Hour Closed-Loop Resilience Guards (Bumpless Transfer, TTL Overwriting Mailboxes, Limit-Cycle Watchdog, Probationary Rollback, & 3-Tier Flight Historian) (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{executive_state.rs, wasd_modulator.rs}`).
- Intent: Prevent multi-hour entropy accumulation across 6–24h autonomous or co-pilot sessions:
  1. **Bumpless Transfer (`WasdSigmaDeltaModulator::seed_bumpless_transfer`):** Pre-warms $\Sigma\Delta$ phase accumulators and carrier states from trailing live `CO-PILOT` velocity so `Observe -> Play` handoffs glide without control jerk.
  2. **Latest-State-Wins TTL Motor Mailbox & Anti-Windup (`LatestIntentMailbox`):** Single-slot overwriting motor mailbox expiring intents older than `2–3` ticks and freezing windup whenever `dt_ms > 200` or `human_focus_hold == true`.
  3. **Immortal HID Spine (`SyntheticScanCodeLedger128`):** Isolates active scan-code release from worker resets/panics.
  4. **Monotonic `capture_qpc_us` + `pipeline_age_us` Sensor Stamps (`TargetScopedFact`):** Aligns delayed OCR/VLM completions against historical QPC capture order rather than wall-clock arrival time.
  5. **Period `1..=8` Limit-Cycle / Buridan's-Ass Breaker (`LimitCycleWatchdog`):** Detects `3x` repeating `(CanonicalStateKey, AffordanceId)` loops without objective progress and masks the looping affordance to force recovery routing.
  6. **Fixed-Slab Arenas (`MarkovTroubleEdge`, `MultiTierFlightHistorian`):** Zero runtime vector growth on hot paths.
  7. **Probationary Canary Auto-Rollback (`ProbationaryCanaryGate`):** Monitors newly promoted primitives/tables over `target_invocations` and automatically reverts to `baseline_generation_id` if mean pain exceeds `baseline + margin`.
  8. **3-Tier Logarithmic Black-Box Historian (`MultiTierFlightHistorian`):** Fixed-capacity `Tier 0` high-rate ring, `Tier 1` `1 Hz` + pain-spike tactical ring, and `Tier 2` `1-min` campaign rollup ring.
- Evidence gate: Stale-TTL drop & windup-freeze test, period-2 `3x` livelock mask test, probationary canary regression revert test, and bumpless carrier pre-seed test.
- Duplication: Baked directly into `executive_state.rs` and `wasd_modulator.rs`; zero new pipe verbs.
- Status: built offline.

#### `PROP-SOMATIC-DRIVE-HAL-01` — Analog-First `SomaticControlFrame`, Friction-Circle `TractionEnvelope`, & Automatic On-Foot vs. Ackermann Vehicle Efference Classifier (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/wasd_modulator.rs`, routed via `ExecutionRequest::somatic_frame` in `executive_state.rs`).
- Intent: Unify analog `ViGEmBus` / XInput vehicle & character control with KBM `WasdSigmaDeltaModulator` fallback under one universal physics representation:
  1. **Unified `SomaticControlFrame`:** Carries `steer_or_strafe_q15`, `longitudinal_stick_q15`, `throttle_rt_u8`, `brake_lt_u8`, `gaze_yaw_rate_q15`, `gaze_pitch_rate_q15`, `action_buttons_mask`, and `suppress_kbm_glyph_flicker` (preventing UE4/UE5 `[A] <-> [E]` HUD prompt strobing during XInput drive), mapping `1:1` to `XUSB_REPORT` or transducing losslessly via `to_planar_move_intent` onto `WasdSigmaDeltaModulator`.
  2. **Friction-Circle `TractionEnvelope` (`/// hot_path`):** Models $\sqrt{F_{\text{lat}}^2 + F_{\text{long}}^2} \le \mu F_z$ across `surface_grip_q16` (`65535` infinite-grip On-Foot bypass, `58000` Dry Asphalt, `38000` Dirt, `12000` Blue Ice), trail-braking `LT`, feathering `RT` under steering load + wheelspin (`modulate_triggers`), and injecting proportional oversteer counter-steer (`compute_oversteer_counter_steer_q15`).
  3. **Zero-Hook Efference Plant Classifier (`classify_locomotion_plant_from_efference`):** Automatically distinguishes `HolonomicOnFoot` from `NonHolonomicAckermannVehicle` (cars, boats, mounts) within ~400 ms from zero-speed lateral steer flow, moving yaw curvature, and `stopping_slip_permille`.
- Evidence gate: On-foot infinite-grip bypass vs. wet-asphalt trigger feathering + counter-steer unit tests, holonomic vs. Ackermann efference classification test, and `SomaticControlFrame -> PlanarMoveIntent` transduction test.
- Duplication: Extends `PROP-WASD-SIGMADELTA-01` (`wasd_modulator.rs`) and `PROP-GAMEPAD-01` without adding external `vigem` crates to `kernel`.
- Status: built offline.

#### `PROP-VIBE-COMPILER-DIALOGUE-01` — 3-Stream Intent-to-Contract Vibe-Compiler (`VibeDirective -> JobCardSpec / GambitReceipt`), Bidirectional Reverse Vibe-Coding, & Tri-Plane Conversational Agency (`FourthWallOperator`, `DiegeticNpc`, `PeerPlayerSocial`) (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/executive_state.rs`) + control (`crates/maelstrom-platform/src/{steward_provider.rs, deck_pipe_server.rs}`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`).
- Intent: Treat plain English as a **Frontend Intent-to-Contract Transpiler** (never a tick-by-tick hot-loop actuator) while giving Maelstrom structured, safety-gated conversational agency across all **three planes** a real player inhabits (**Fourth-Wall Operator**, **In-World NPCs**, and **Other Players**):
  1. **3-Stream Multimodal Vibe-Compiler (`compile_vibe_directive`):** Fuses operator `VibeDirective` prose, attached `.mpck` Dashcam / Co-Pilot recording spans (`attached_recording_span`), and replay/Glass `ObservationPin` spatial lassos (`player_report_pin`) into typed `Candidate`-clamped `JobCardSpec` contracts (`stance_override: IntentAllocation`, `stages: Vec<JobStage>` with distilled `LadderRung` / `TON` stabilization timers, `hard_inhibits: Vec<LadderContact>` `XIO` vetoes, and `JobStopPolicy` with `CompletionAction`), clamping `requested_detent <= max_allowed_detent` and dry-running against Shadow tag frames.
  2. **Dynamic GBNF Grammar Clamp & `"Show-Me"` Ambiguity Pinning (`build_job_card_gbnf_grammar`, `AmbiguityPin`):** Constrains local/LAN Steward workers (`steward_provider.rs`) to valid workspace tags + `FROZEN_NATIVE_LEXICON` + legal detents (`0..=max_allowed_detent`), converting any ungrounded English noun (e.g. `"alchemy ingredients"`) into a 1-click `"Show-Me"` `AmbiguityPin` on the Hypervisor Glass (`resolve_ambiguity_pin_on_job_card`) and blocking live `Play` until grounded or skipped.
  3. **Bidirectional Reverse Vibe-Coding & Mid-Run Steering (`describe_job_card_in_plain_english`, `apply_vibe_refinement_delta`):** Renders any `JobCardSpec`—including manual View-B PLC `TON`/`XIO` edits—back into a 4-line Plain-English `GambitReceipt`, and compiles conversational mid-run nudges (*"Too timid, push faster and stop checking small urns"*) into atomic live `IntentAllocation` + `hard_inhibits` updates.
  4. **Tri-Plane Conversational Agency (`ConversationAudiencePlane`):**
     - *Plane 1 — `FourthWallOperator` (`FourthWallTurn`):* Breaks the fourth wall on the Hypervisor Glass (`Ctrl+Space` Clip-and-Talk composer in `studio_shell.rs`) to ask 1-click clarifying questions, explain snags/canary rollbacks, or confirm risky branches.
     - *Plane 2 — `DiegeticNpc` (`evaluate_npc_dialogue_turn`):* Reads branching NPC dialogue options, unconditionally vetoes `PreservationPolicy` / `hard_inhibits` violations (Crown Shop, Delete, Realms, Purchase), auto-selects unambiguous policy-safe objective choices, and breaks the fourth wall when choices are costly/irreversible or tied.
     - *Plane 3 — `PeerPlayerSocial` (`evaluate_peer_social_turn`):* Separates multiplayer whispers/invites/chat from NPC dialogue; **unconditionally** latches `takeover_latched` + host `pause` + emergency key release on any `ModerationOrGmPrompt` / human-presence check (never bluffing or evading), defers whisper-pause until safe anchor if currently in lethal melee combat while alerting the operator immediately, and restricts optional outbound acknowledgments strictly to allow-listed workspace quick-chat/emote tokens (`BoundedCannedQuickChat`, zero unconstrained LLM public chat).
- Evidence gate: `VibeDirective -> JobCardSpec` detent-clamp + Shadow dry-run + `AmbiguityPin` resolution test, View-B `TON` edit reverse-vibe `GambitReceipt` sync test, `DiegeticNpc` Crown-Shop veto + costly-choice fourth-wall escalation test, and `PeerPlayerSocial` GM-check hard-pause + host pipe whisper-pause test.
- Duplication: Consolidates directly into `executive_state.rs`, `steward_provider.rs`, `studio_shell.rs`, and `"executive-frame"` / `"executive-step"` (`PROP-EXECUTIVE-CONSOLIDATION-01`, `PROP-STUDIO-STEWARD-01`, `PROP-PLC-01`); zero new crates and zero new pipe verbs.
- Status: built offline.

#### `PROP-PROTAGONIST-MCE-01` — Guided-NPC Leash + "Main Character Energy" (`ProtagonistHomeostasis`, `DirectorCue`, *The Sims* Smart Objects, Hero Gaze, & Risk-Adjusted Initiative) (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{gamer_cognition.rs, executive_state.rs}`, composing with `goap.rs`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`) + control (`crates/maelstrom-platform/src/deck_pipe_server.rs`).
- Intent: Bridge rigid PLC macros and natural co-piloting by modeling Maelstrom as an **intrinsically motivated Protagonist on a Guided-NPC Director Leash** (`AutonomyTier::{StrictScript, GuidedNpc, TetheredExplorer, ProtagonistMce}`):
  1. **Zero-Dead-Air Momentum (`ProtagonistHomeostasis::step_dead_air_stagnation`):** Tracks `combat_readiness_deficit_q16`, `logistics_clutter_q16`, and rising `narrative_momentum_urge_q16` (`Anti-Statue Drive`) during idle dead air so Maelstrom naturally preps buffs, clears bag clutter, and centers camera on exits instead of freezing at `(0, 0)`.
  2. **Environmental Smart Object Beacons (`SmartObjectAdvertisement`, `score_smart_object_utility_q16`, `/// hot_path`):** Every verified UI widget, anvil, chest, cover pillar, or desktop icon broadcasts its homeostatic satisfaction vector (`+vitality`, `+loot_yield`, `+clutter_relief`, `+quest_progress`, `-hazard_cost`), scored in `< 1 us` against `ProtagonistHomeostasis` + `IntentAllocation` and chained via `goap.rs`.
  3. **Director Barks & Spatial Pings (`DirectorCue`, `BarkIntent`):** Weaves `Alt+Click` polar spatial pings (`ContextualPing`) and squad barks (`HoldAndPrep`, `PressAdvantage`, `SweepAndLoot`, `DisengageToSafe`) into the active `JobCardSpec` without aborting or restarting the overarching mission.
  4. **Hero Gaze Framing & Risk-Adjusted Initiative (`compute_hero_gaze_lead`, `score_risk_adjusted_initiative_q16`):** Leads body turns by `150–250 ms` with upper-center golden-ratio horizon framing (`+0.118`), rewards decisive tempo when `TTF > TTR`, and streams concise first-person tactical rationale into `/umwelt/monologue/stream`.
- Evidence gate: Dead-air urge ramp/reset test, Smart Object clutter-vs-hazard utility test, golden-horizon Hero Gaze lead test, tempo-vs-lethal initiative test, and live DirectorCue host pipe test.
- Duplication: Extends `gamer_cognition.rs`, `executive_state.rs`, and `goap.rs` in-place; zero new crates.
- Status: built offline.

#### `PROP-UMWELT-VFS-CEREBELLUM-01` — Plan 9 + Windows NT Typed `/umwelt` Reality VFS, Brooks' Subsumption Bus, Albus's 1975 CMAC Cerebellum, 1980s IMM Fire-Control Lead, Pearl *do*-Calculus Lift, & Zero-Entropy Telemetry Economy (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/{executive_state.rs, gamer_cognition.rs, metabolic_refinery.rs}`).
- Intent: Anchor Maelstrom as an **Embodied Operating System for Virtual Worlds & Un-API-able Legacy/Robotic Surfaces** by pairing typed OS object namespaces with ultra-fast `/// hot_path` classical control and causal data thermodynamics:
  1. **Typed `/umwelt` Virtual Reality Filesystem (`CANONICAL_UMWELT_MOUNTS`, `umwelt_fnv1a_hash`, `check_umwelt_write_acl`):** Interns compile-time `u32` FNV-1a path hashes for `/umwelt/self/{vitals,motor,homeostasis}`, `/umwelt/world/percepts`, `/umwelt/glass/focus`, `/umwelt/deck/active`, `/umwelt/gm/side_quests`, and `/umwelt/monologue/stream`, enforcing Windows-NT-style typed capability ACLs (`ReadOnlySensor`, `GuardedMotorSink` requiring `Calibrate`/`Play` + single-owner lease, `AtomicContractSlot`, `AppendMonologue`).
  2. **1970s–1990s Sub-Microsecond Control Revival (`gamer_cognition.rs`):**
     - *Brooks' 1986 Subsumption Arbiter (`SubsumptionLayer`, `subsumption_arbitrate_index`):* Layer-0 survival/cliff/keep-out reflexes physically subsume Layer-1 Director pings, Layer-2 Markov combat vetoes, Layer-3 GOAP travel, and Layer-4 curiosity/prep wires with zero planner bottleneck.
     - *Albus's 1975 4-Tile CMAC Cerebellum (`AlbusCmac4Tile`):* Fixed `512-byte` (`4 × 64` overlapping `i16` `Q8.7` cells) online cerebellar motor residual learner (`predict_q7`, `train_lms_q7`) eliminating local slip/aim error in microseconds with zero catastrophic forgetting across distant speed regimes.
     - *1980s Naval/Fighter 3-Mode IMM Lead Solver (`ImmTargetLeadTracker`):* Switches fire-control intercept lead across `ConstantVelocity`, `Decelerating`, and `TelegraphLunging` the instant startup frames tip likelihood.
  3. **Pearl *do*-Calculus & Zero-Entropy Telemetry Economy (`metabolic_refinery.rs`):**
     - *`CausalInterventionCounts::causal_lift_permille`:* Separates `do(Action)` from passive `observe(NoAction)` to prevent superstitious correlations (*"pressed Heal during lethal bleed -> died"*) from entering `LadderRung`s.
     - *`ImmunologicalAntibodyBank`:* Fixed 32-slot `u64` perceptual hash ring suppressing repeated VLM hallucinations via nanosecond `POPCNT` Hamming checks (`is_suppressed`).
     - *`harvest_zero_entropy_telemetry`:* Turns frame-time jitter into scene-complexity surge alerts, human UI hover reversals into cognitive-friction scores, and survived `<= 5%` HP near-misses into `10x` Markov boundary-gradient multipliers.
- Evidence gate: `/umwelt` read projection + `GuardedMotorSink` Observe-rejection tests, Layer-0 Subsumption preemption test, CMAC zero-catastrophic-forgetting local convergence test, IMM lunge-lead switch test, Pearl negative-lift heal test, antibody Hamming suppression test, and `10x` near-miss harvest test.
- Duplication: Composes directly with `ternary_hdc.rs` (Kanerva 10k-bit VSA), `native_lexicon.rs`, `metabolic_refinery.rs`, and `wasd_modulator.rs` (`SomaticBodyHal`); **no separate `contracts` crate created** (`maelstrom-core` is the single kernel contracts crate).
- Status: built offline.

#### `PROP-EPISTEMIC-GAMEMASTER-01` — Risk-Adjusted Epistemic Hunger & Dual-Speed GameMaster (`0.2–1 Hz`) vs. GamePlayer (`60 Hz`) Tethered Side-Quest Engine (`built offline`)
- Layer: kernel (`crates/maelstrom-core/src/executive_state.rs`) + presentation (`crates/maelstrom-ide/src/studio_shell.rs`) + control (`crates/maelstrom-platform/src/deck_pipe_server.rs`).
- Intent: Turn workspace ignorance into a bounded, risk-aware curiosity drive while splitting strategic campaign pacing (**GameMaster**) from 60 Hz somatic survival (**GamePlayer**):
  1. **Risk-Adjusted Epistemic Hunger (`compute_curiosity_utility_q16`, `/// hot_path`):** Scores open topological frontiers, sparse/bimodal Markov edges, and peripheral novelty beacons via $\frac{w_c (N + U)}{T_{\text{detour}}(1 + 4H)}$ — collapsing curiosity toward `0` whenever hazard/pain rises and unlocking exploration when rooms clear.
  2. **Campaign Stagnation & Grinding Burnout Detector (`diagnose_campaign_stagnation`):** Monitors `d(Yield)/dt` and `d(InfoGain)/dt` plateaus (`>= 5 min`) to pitch `QuestArchetype::StrategicRealignment` pivots instead of grinding depleted spawns or full bags.
  3. **Playable Tethered Side-Quest Cards (`EpistemicSideQuest`, `CuriosityAllowance`, `DetourResumePolicy`):** Packages exploration, empirical mechanic tests (`MechanicHypothesisTest`), and wet/ice motor drills (`SomaticMasteryDrill`) into auditable cards governed by `AutonomyTier` (`StrictScript` suppresses; `GuidedNpc` pitches Glass toasts; `TetheredExplorer`/`ProtagonistMce` auto-approves within `CuriosityAllowance`) and enforced by `step_active_detour_tether`, which immediately pops the detour and rubber-bands to `ReturnToBreadcrumb` if hazard, ticks, or radius exceeds its leash.
- Evidence gate: High-hazard curiosity collapse test, campaign stagnation detection test, `GuidedNpc` toast vs. `TetheredExplorer` auto-approval test, and mid-detour hazard-spike rubber-band abort test.
- Duplication: Consolidates into `HostExecutive` (`"executive-frame"` / `"executive-step"`) and `StewardDrawerState`; zero new crates and zero new pipe verbs.
- Status: built offline.

---

### End-to-End Implementation Process & Full-Ledger Priority Triage (What We Build First to Train & Calibrate Maelstrom + Marionette)

Cross-referencing **all** active entries in `PROPOSED_CHANGES.md` (Waves 1–4, 2026-12-06 `ShadowEcsWorld`, 2026-12-07 `Tray / Steward / Progressive UI / Epigenetic / Valence / Umwelt / Twin / Refinery / Glass / FocusMux / Latency`, and 2026-12-08 `Host Runner / Commissioning / Gamer-Markov / SQVS`) reveals a strict causal dependency chain:

- **Why earlier live sessions stalled or spawned one-off scripts:** The offline brain (`ShadowEcsWorld`, `MultiRadixStateFrame`, `TernaryHv10k`, `DurableOperationScheduler`, `MenuGraphSpec`, `OnboardPermissionMode::Calibrate`, and `PROP-LATENCY-FASTPATH-01`) is **already built**, while UI/VLM polish (`PROP-STUDIO-STEWARD-01`, `PROP-TACTICAL-GLASS-01`, `PROP-REMOTE-GATEWAY-01`, `PROP-EPIGENETIC-TRAITS-01`) sits downstream of having calibrated workspace sensors and verified bindings. The **single missing bridge** is the **host-internal sensorimotor calibration + causal grading loop** inside `RustJobDeckHost`.

#### Master Build Rings (Ordered by Immediate Training & Calibration Unblocking ROI)

| Build Ring | Proposals Included | Exact Files / Modules to Build | Why This Exact Position in the Sequence |
| --- | --- | --- | --- |
| **Ring 0 — Immediate Live Training Unblocker *(BUILD FIRST)*** | **`PROP-HOST-CALIBRATION-RUNNER-01`** (`PIPELINE.md` `P-48`) + **`PROP-TRAY-SUPERVISOR-01`** (shadow-binary `"host-reload"`) | 1. `crates/maelstrom-reflex/src/flow_kinematics.rs` (`phase_correlation_shift`, FoE divergence, vertical parallax)<br>2. `crates/maelstrom-platform/src/{leaf_executor.rs, deck_pipe_server.rs}` (`"run-card"`, `"run-curriculum"`, `live_ui_menu_traverse`, `CalibrationTally` auto-promotion, `Stall` repro export, `"override-actuate"`, `"host-reload"`)<br>3. Drain `RETIRING_ACTUATING_EXAMPLES` in `crates/xtask/src/glassbox.rs` | **Unblocks live Maelstrom/Marionette training immediately.** Gives `RustJobDeckHost` its own closed-loop `Before Frame -> Act -> After Frame -> Grade -> Promote/Stall` engine so Claude's `nav_controller` (`P-48`) and every future test run *inside Maelstrom* with zero `.exe` file-lock friction and zero one-off scripts. |
| **Ring 1 — Zero-Prior Autonomous Commissioning *(BUILD SECOND)*** | **`PROP-AUTONOMOUS-COMMISSIONING-01`** (Stages 0–4) + **`PROP-SQVS-QUALIFICATION-01`** (`Gates A & B` + `docs/SQVS.md`) | 1. `crates/maelstrom-core/src/engine_profiler.rs` + `client_probe.rs` (`OnboardingStage` FSM, anti-cheat `Detent 0` clamp, `SelfCalibratedKinematics`, `ControlTopology`)<br>2. `crates/maelstrom-platform/src/{hud_discovery.rs, font_bootstrap.rs, autocalibrate.rs}` (camera-wiggle zero-motion HUD extractor, Auto-Font-Atlas, stepped gaze + Box-Step keymap matrix)<br>3. `docs/SQVS.md` (`SQCF` generator) | **Eliminates human/LLM workspace setup.** Uses Ring 0's host trial runner + `flow_kinematics` to self-discover camera `rad/px`, HUD widgets, custom fonts, safe menus, and keymaps on any game window (`Minecraft`, `Wizard101`, `Dodge`, new titles) in ~30–60s. |
| **Ring 2 — Online Predictive Brain & Homeostatic Survival *(BUILD THIRD)*** | **`PROP-GAMER-MARKOV-BRAIN-01`** + **`PROP-EGOCENTRIC-UMWELT-01`** + **`PROP-VALENCE-GOVERNOR-01`** | 1. `crates/maelstrom-core/src/gamer_cognition.rs` (`GamerFocusScratchpad[7]`, universal `TTF/TTR`, `EntityHabitCache`, `InputBufferPhaser`)<br>2. `crates/maelstrom-core/src/markov_troubleshooter.rs` (`CanonicalStateKey`, 24B `MarkovTroubleEdge`, `TernaryHv10k` prior, `< 1 ms` backward hazard propagation $H(S)$)<br>3. Polar `EgocentricFrame` + `agency_discrepancy` + `ValenceState` governor frame | **Makes self-play & live training smart on tick 1.** Once Ring 1 calibrates the body and HUD, Ring 2 learns causal fault/goal transitions live in $O(1)$ per action, vetoes multi-step traps (`H(S)`), detects wall snags via efference copy, and compiles proven `N >= 20` chains into `LadderRung` cards. |
| **Ring 3 — Co-Habitation Glass, Progressive Studio & Steward *(BUILD FOURTH)*** | **`PROP-TACTICAL-GLASS-01`** + **`PROP-FOCUS-MUX-01`** + **`PROP-STUDIO-PROGRESSIVE-UI-01`** + **`PROP-STUDIO-STEWARD-01`** | 1. `overlay_window.rs` (`WDA_EXCLUDEFROMCAPTURE`, `WS_EX_NOACTIVATE`) + `FocusMux` burst preemption<br>2. `studio_shell.rs` (`Player..Architect` 4-ring filter, Think-Space Markov fault-chain viewer, `Ctrl+K` Steward drawer)<br>3. `steward_provider.rs` (`SameHost | RemoteHost | RemoteService` + GBNF + `RefusalTrap`) | **Multiplies operator velocity without blocking core autonomy.** Layers non-intrusive overlay glass, plain-English fault clips, and local/LAN MoE Steward proposals on top of an already self-calibrating, self-verifying Rust core. |
| **Ring 4 — Long-Horizon Refinery, Digital Twin Polish & Mobile *(BUILD FIFTH)*** | **`PROP-METABOLIC-REFINERY-01`** + **`PROP-DIGITAL-TWIN-01`** + **`PROP-EPIGENETIC-TRAITS-01`** + **`PROP-REMOTE-GATEWAY-01`** | 1. `mpck_tools.rs` single-pass `RefineryYield` + `/cortex/universal/` quotienting<br>2. `mimicry.rs` `DigitalTwinProfile` (`SomaticTwinParams` + `ΔTwin` Socratic pinning)<br>3. `TraitArtifact` consolidation + authenticated Tailscale/TLS mobile gateway | **Compounds multi-hour sessions.** Harvests recorded live runs from Rings 0–3 into cross-game `/cortex/universal/` priors, human-indistinguishable Twin kinematics, and remote phone supervision. |

#### Step-by-Step Implementation Process (Enforced on Every Ring)
1. **Claim & Coordinate (`claims.json` / `PIPELINE.md`):** Declare exact owned files first; respect active sibling lanes (e.g. `P-48` reserves `nav_controller.rs` and `position_hud.rs` for Claude while Gemini builds `flow_kinematics.rs` and the `RustJobDeckHost` `run-card`/`run-curriculum` runner).
2. **Offline Kernel & Fixture Proof First:** Implement pure math/FSM logic in `maelstrom-core` / `maelstrom-reflex` with `0` `unwrap`/`expect`, documented `// SAFETY:` on any Win32 boundary, synthetic perturbation/replay fixtures, and `ModuleRegistry` capability wiring (`0` unused modules).
3. **Host Integration, Never Standalone Binaries:** Expose every capability as a typed `RustJobDeckHost` command + MCP tool (`Observe` / `Propose` / `Actuate`), shrinking `RETIRING_ACTUATING_EXAMPLES` as legacy `examples/*.rs` probes are superseded.
4. **Local Gate & Live `SQCF` Receipt:** Commit owned paths explicitly through `cargo xtask gate` (`Local-Gate:` stamped) + `cargo xtask check`, refresh the shadow-copied resident host via `"host-reload"`, and record live `Calibrate` -> `Verified` promotion receipts (and negative controls!) in `docs/coordination/LIVE_QUALIFICATION_RECORD.md`.






#### `PROP-ASSET-CODEX-01` — engine-family codex extractors from the attached client's own install, fed into `ExternalPrior` and falsified live (`partly built`)
- Layer: kernel contract (`crates/maelstrom-core/src/external_prior.rs`, `engine_profiler.rs`) + control extractors (`crates/maelstrom-platform/src/bedrock_codex.rs` first; KingsIsle WAD next) + host (`RustJobDeckHost` attach).
- Intent: pre-context Maelstrom with what a game's own files state, with no per-game hand entry and no wiki or model guess for anything the files say. On attach, Marionette resolves the target window's executable (query-only handle), finds the install root from it, and `EngineFamilyProfiler` picks the extractor for that family (`BedrockUwp` → vanilla behaviour-pack `.brarchive` reader; `GamebryoWad` → WAD reader; Unity/Unreal/Godot → their reflection dumps when a game needs them). Each extractor emits one game-neutral `CodexEntry` (archetype id, display name, disposition, unprovoked and provoked targets, harm modes, health, speed, hitbox, avoids, tempt items, loot) written to `games/<id>/entities.json` and loaded as `ExternalPrior::StaticFact`s with provenance = sha256 of each source file and the client image hash. Trust follows the existing ladder: installed-asset facts start one rung above wiki priors, a client-hash change demotes them (`on_binary_hash_changed`) and triggers re-extraction, and live evidence confirms or contradicts each fact (`record_evidence`).
- Self-test (Maelstrom and Marionette jointly): every codex claim is a falsifiable hypothesis with a Calibrate trial. Examples: "cow is Passive" → punch a cow, expect it to flee, never to approach; "zombie targets player within 35" → observe from a distance, expect an approach; "chicken health 4" → count hits to despawn. A trial result increments the prior's confirmations or contradictions; a contradicted fact is quarantined for that profile, never silently rewritten. Marionette checks the extractor itself: archive parse round-trips, every entry's source hash still matches, and re-running extraction on an unchanged install is byte-identical.
- Evidence gate: offline fixture tests per extractor (round-trip, truncated archive fails closed, stacking order, disposition rules incl. anger groups); one live Calibrate receipt per disposition class before any codex fact drives Play decisions.
- Status: **partly built.** `bedrock_codex.rs` compiles 131 Bedrock entities from the attached window (34 Hostile, 19 Neutral, 24 Passive, 40 Inert, 14 Unclassified); the resident host runs it as `compile-codex {slug, hwnd}` (CLI: `maelstrom-runner --compile-bedrock-codex --hwnd`). The game-neutral `CodexEntry` (`crates/maelstrom-core/src/entity_codex.rs`) hangs each entry on the existing lexicon skeleton as a Candidate `ArchetypeBlueprint` under `/world/active_zone/occupants`, using 15 new frozen labels (`reality.entity.neutral|passive|inert`, `reality.hazard.melee|explosion|status_effect`, `knowledge.prop.display_name|health_max|hitbox_width|hitbox_height|move_speed|aggro_radius|attack_damage|harm_modes`, `knowledge.rel.targets|targets_when_provoked|avoids|tempted_by`) and `ProvenanceOrigin::StaticAssetExtract`; re-extraction never overwrites hand-seeded archetypes. Known misreads still to fix: bee, polar bear and piglin read Hostile, zoglin reads Neutral; warden, creaking and ender dragon are left Unclassified. Not yet built: running `compile-codex` automatically on attach, live per-sighting instances (`spawn_archetype` with `ScreenRect` anchors), the live overlay, the self-test trials, and block properties (Bedrock compiles vanilla block hardness into the executable; no data file states them).
- Duplication: extends `PROP-EXTERNAL-PRIOR-TRUST-01` (trust ladder) and `PROP-ENGINE-AUTOPROFILER-01` (family detection); supersedes the wiki-first path of `PROP-DISTILL-01` for any fact an installed asset states. Zero new crates.

#### `PROP-LOOP-INTENT-ACT-01`: the main loop acts on a guided intent by itself (`perception, skeleton tags and decide stage built; act stage proposed`)
- **Revised 2026-12-10 (owner direction): decisions are ladder rungs over soft-path tags, not host code.** Packs only mount data on the skeleton. Maelstrom's rungs decide, and cards execute with fill-ins from tags. Read the act stage below in that shape: approach, strike and cadence become rungs and `card.*` coils, not branches inside `step_closed_loop_organs`.
  - Built `5168ad34`: the host keeps the selected pack's `ShadowEcsWorld` and projects it each tick into a host-owned `TagDatabase` as `<path>#<label>` tags (`RustJobDeckHost::step_skeleton`, `skeleton_tags()`).
  - Built (this slice): `maelstrom-core/src/skeleton_ladder.rs` `SkeletonLadderProgram` scans rungs over those tags and turns energized `card.*` coils into `CardRequest {card_id, params}`. Coils may not write observations, and a card with a missing fill-in is withheld.
  - Still open:
    - the host scans a program each tick, which needs `deck_pipe_server.rs`, claimed by `MC-OBSERVED-RESUME-01`;
    - a card executor runs `CardRequest`s through the actuator, including holds, which needs `safe_input_actuator.rs`, claimed by the same task;
    - occupant and target tags (collection binding) give rungs a bearing and a range.
- Layer: control (`crates/maelstrom-platform/src/deck_pipe_server.rs`: `run_bounded_tick` / `step_closed_loop_organs` and the resident serve loop); reuses kernel `card_stack::GoalIntent`, `steering`, `nav_controller`, and `maelstrom-reflex::target_tracker`. No new controller module.
- Problem (2026-12-10, live Minecraft): the only way to make Maelstrom chase and hit a mob was a client sending `run-card` batches one at a time, each with its own countdown, with turn, walk and swing chosen by the client. That is a hand-driven script, not the system acting. The map of what exists:
  - `host-tick` (`run_bounded_tick`) perceives and journals but dispatches nothing.
  - Its card stack decides legality, fizzle and resolution, but sends no input.
  - The host only ticks when a pipe command arrives.
  - The only perceive-decide-act loop is W101's `PlatformRuntimeRunner` (`w101-builtin`).
- Built (`c6b22895`): the loop's `ByteTrackAssociator` now gets real detections every tick from the perception source the selected pack declares (`provides_data` adapter hook `entity_sight.superflat`; Minecraft declares `world.creatures_on_screen`). The tick's `primary_target` is a tracked creature, with velocity and lead position.
- Proposed act stage, with every piece reused:
  1. **Intent:** `card_stack.set_goal(GoalIntent)` from a pipe command, e.g. `intent-set {kind:"strike", target:"primary", swings, duration_ms}`. The goal outlives the stack, as `PROP-INTENT-01` already requires.
  2. **Decide, inside `step_closed_loop_organs`:** runs only while a goal is set, the session lease is held (`4f711c79`), and the `DispatchSupervisor` allows dispatch.
     - The primary track's `lead_position` gives the bearing; `steering::compute_steering_moving_target` gives the angle error.
     - `leaf_executor::steering_error_to_relative_look_dx` turns it into mouse counts.
     - `NavController` decides step, hold, and the hazard, fall and health aborts.
     - On-screen size, or memory range when `mem-scan entities` is available, decides arrival. Arrival switches approach to strike.
     - Strike cadence comes from `maelstrom_vm::CooldownPolicyState`, set at least to the mob's 500 ms hurt window.
  3. **Act:** the existing `FailSafeInputActuator` calls. MoveForward is held across ticks with the look applied each tick, and Attack is tapped on cadence, so inputs overlap rather than running as separate cards. The one change: `ChordPart` taps must accept a mouse button (today they are refused at `safe_input_actuator.rs:1486`).
  4. **Self-tick:** while a goal is active, the resident serve loop steps `run_bounded_tick` between pipe requests at the capture rate. With no goal, behaviour is unchanged.
  5. **Verify:** each strike is graded by `grade_entity_trial` `HitReaction`. When the health address is known (`mem-scan values`), the drop in health grades it instead. Receipts go to the calibration ledger, so Attack can earn `Verified`.
- Contract changes (the reason this is written down before it is built):
  - `host-tick` may now send input.
  - The host may act without an incoming command.
  - Both apply only while an explicit goal is set, under the session lease, the supervisor, the Escape hard stop and human takeover. Any of those clears the stack and releases held input, and the goal is kept for re-planning.
  - `Observe` mode never acts.
- Evidence gate:
  - Offline tests with synthetic frames: approach, strike cadence, release on abort, and nothing sent without a goal.
  - Then one live Calibrate run in which the loop alone turns, walks and hits a pig, recorded in `LIVE_QUALIFICATION_RECORD.md`.
- Duplication: replaces the hand-driven `run-card` chains used on 2026-12-10, and the standalone pursuit controller drafted and deleted that day.
