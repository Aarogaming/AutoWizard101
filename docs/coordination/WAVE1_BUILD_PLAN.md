# Wave 1 Build Plan — Lock the Floor (Audited End-to-End Handoff)

**Branch:** `maelstrom/rust-architecture-v1` (or feature branches per slice)  
**Parent register:** `docs/coordination/PROPOSED_CHANGES.md` (Section C0)  
**Baseline rule:** **Zero new production dependencies** (`Cargo.toml` / `.csproj` production deps unchanged; pure Rust/C#/Python stdlib + existing crates only).  
**Core separation invariant:** **Thin adapters, capable core.** Keep game adapters strictly game-specific (data, keybinds, game-only mechanics). All generic capabilities (PLC ladder logic, PackML dispatch, safety vetoes, kinematics, OCR/Lab-HSV/pHash sensors, ACH diagnosis, windowed watchdogs, replay scoring) live in `maelstrom-core`, `maelstrom-platform`, and shared C#/Python tooling.

---

## 1. Anti-Duplication Rules (Pre-Flight Audit Findings)

Do **not** create parallel implementations of modules that already exist in the repository:

| Existing Module | Already Contains | How Wave 1 Must Use It |
| --- | --- | --- |
| `crates/maelstrom-core/src/adapter_manifest.rs` | `AdapterManifest` with `#[serde(deny_unknown_fields)]`, `SensorBinding`, `FunctionBinding`, `SkeletonSlotState` | Extend with `#[serde(default)]` optional fields in lockstep across Rust, C#, and Python so existing `manifest.json` files stay valid. |
| `crates/maelstrom-core/src/dispatch_supervisor.rs` | `DispatchSupervisor`, `DispatchState`, `PauseTrigger`, `OperatingMode` | Extend `DispatchState` / `PauseTrigger` with `Holding` (internal fault) vs `ImplicitlyPaused` (`Suspending`). Do **not** create `packml.rs`. |
| `crates/maelstrom-core/src/safety_veto.rs` | `SafetyVetoFilter`, `SafetyVetoReason`, `SafetyVetoOutcome` | Extend with workspace `keep_out_semantics` and `ReversibilityTier::Irreversible` confirmation gating. Do **not** create a second veto filter. |
| `crates/maelstrom-core/src/kinematics.rs` | `WindMouseGenerator`, `BezierTrajectoryGenerator`, `FittsLawModel`, `DwellProfile` | Add `MinimumJerkGenerator` directly inside `kinematics.rs`. |
| `crates/maelstrom-core/src/predictive_rollout.rs` | `PredictiveRolloutEngine`, `PredictionFailureCause`, `ModelSurpriseObservation` | Consume/extend `PredictionFailureCause` from the new `<1 ms` ACH diagnosis module. |
| `crates/maelstrom-core/src/gameplay_pause_clock.rs` | `GameplayPauseClock`, `ClockState` | Reuse for Simulation Proper Time vs Wall-Clock Time; do **not** add a second pause clock. |
| `crates/maelstrom-w101/src/spellbook_controller_schema.rs` | `CompareOp`, `LadderContact`, `LadderCoil`, `RungEvaluationResult`, `LadderRung`, `scan_ladder_logic` | Lift into `crates/maelstrom-core/src/ladder_logic.rs` and `pub use` back in `maelstrom-w101` so `crates/maelstrom-ide/src/ladder_logic_inspector.rs` works for every game with zero breaking changes. |
| `crates/maelstrom-core/src/maelstrom_vm.rs` | `ShadowObserver`, `FlightRecorderBuffer`, `DualChannelVoter`, `TriggerBus` | Leave intact for Wave 2 reuse; do **not** duplicate. |
| `crates/maelstrom-core/src/decision_record.rs` & `capability_token.rs` | `CounterfactualReplayDiff`, `Unverified<T>`, `Verified<T>`, `InputLeaseToken` | Reuse in Wave 2/3; do **not** duplicate. |

---

## 2. Ordered Execution Slices (`W1-1` → `W1-6`)

Land **one gated commit per slice** via `git commit -m "..." -- <owned files>` (passing `.githooks/pre-commit` on every commit). Never bypass the pre-commit hook.

### Slice `W1-1` — Canonical 5-Block Manifest & Reversibility Parity (`PROP-ADAPTER-01` + `PROP-SAFETY-REV-01`)
- **Owned files:**
  - `crates/maelstrom-core/src/adapter_manifest.rs`
  - `crates/maelstrom-core/src/mimicry.rs` (if adding `Unbound` / `Provisional` to `BindingStatus`, keeping existing variants intact)
  - `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs`
  - `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterManifest.cs`
  - `tools/adapter_manifest.py`
  - `games/minecraft/manifest.json`
  - Tests: `crates/maelstrom-core` unit tests, `ProjectMaelstrom.Tests` `GameAdapterSkeleton` tests, `tools/tests/test_adapter_manifest.py`
- **Changes:**
  1. Add optional backward-compatible (`#[serde(default)]`) fields to `AdapterManifest`: `archetype` (`3d-action | macro-ui | turn-based | desktop`), `engine_compat`, `game_build_fingerprint`, `keep_out_semantics` (`Vec<String>`), and `default_reversibility` (`Reversible | Costly | Irreversible`).
  2. Add optional `reversibility` on `FunctionBinding` / `SkeletonSlotState` and optional `phases` (`Vec<String>`) on `SensorBinding`.
  3. Support `Unbound` and `Provisional` alongside `Candidate` and `Verified` slot lifecycle states (defaulting safely on legacy JSON).
  4. Add a shared JSON parity fixture (minimal v1 legacy + full 5-block v1 manifest + unknown-field rejection case) verified identically across Rust, C#, and Python.
- **Verification commands:**
  - `cargo test -p maelstrom-core -- adapter_manifest`
  - `$env:DOTNET_PROCESSOR_COUNT='2'; dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter "FullyQualifiedName~GameAdapter"`
  - `python -m unittest discover -s tools/tests -p test_adapter_manifest.py`

### Slice `W1-2` — Default Sensors, Lab/HSV Invariance, Hysteresis & pHash (`PROP-SENSOR-DEFAULT-01` + `PROP-HYSTERESIS-01`)
- **Owned files:**
  - `crates/maelstrom-core/src/signal_cv.rs` (new, pure `#![forbid(unsafe_code)]` Rust)
  - `crates/maelstrom-core/src/state_hash.rs` (new, pure `#![forbid(unsafe_code)]` Rust)
  - `crates/maelstrom-core/src/lib.rs`
  - `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs`
  - `ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromDesktopSensors.cs`
  - Tests in `crates/maelstrom-core` and `ProjectMaelstrom.Tests`
- **Changes:**
  1. `signal_cv.rs`: pure-Rust `[0.0, 1.0]` deadband hysteresis monitor (`trigger_below`, `reset_above`, dwell), allostasis derivative ($\Delta / \Delta t$), and Eurorack `CV`/`Gate` DSP helpers (`SlewLimiter`, `Differentiator`, `Comparator`, `SampleAndHold`).
  2. `state_hash.rs`: fast 8×8 structural edge-grid perceptual hash (`u64` Hamming distance) + transition graph tracker (`(prev_hash, action_id) -> next_hash`) that flags unseen off-graph frames in `< 1 ms`.
  3. `MaelstromDesktopSensors.cs` & `GameAdapterSkeleton.cs`:
     - Add pure-C# sRGB → HSV/CIELAB chroma ratio bar-gauge evaluation (resilient to day/night tint and low-HP red vignettes).
     - Wire default `template_match` (via existing `MaelstromRustBridge.TryFindTemplateBgra`) and default local OCR fallback into `GameAdapterSkeleton.EvaluateFrame` so adapters need zero custom C# sensor code.
     - Add `SaveSnapshotGuard` helper (directory hash check + rollback copy for single-player training workspaces).
- **Verification commands:**
  - `cargo test -p maelstrom-core -- signal_cv state_hash`
  - `$env:DOTNET_PROCESSOR_COUNT='2'; dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter "FullyQualifiedName~GameAdapter|FullyQualifiedName~MaelstromDesktopSensors"`

### Slice `W1-3` — Input Hygiene, Dual-Dispatch Scan Codes, MJT & Runtime Binding (`PROP-ACTUATION-01`)
- **Owned files:**
  - `crates/maelstrom-core/src/kinematics.rs`
  - `crates/maelstrom-platform/src/safe_input_actuator.rs`
  - `crates/maelstrom-platform/src/keybind_import.rs` (new, read-only plain-text parser)
  - `crates/maelstrom-platform/src/lib.rs`
  - `ProjectMaelstrom/ProjectMaelstrom/Utilities/JobDeckHost.cs`, `MaelstromCli.cs`, `MaelstromTrayHost.cs`, `ProgramHarnessRouter.cs`
  - Tests in `crates/maelstrom-core`, `crates/maelstrom-platform`, and `ProjectMaelstrom.Tests`
- **Changes:**
  1. `kinematics.rs`: add `MinimumJerkGenerator` implementing $x(t) = x_0 + (x_f - x_0)(10s^3 - 15s^4 + 6s^5)$ with Fitts's-law corrective sub-movement + AIMD cadence backoff helper.
  2. `safe_input_actuator.rs`: add `SendInputScanCodeBackend` implementing `RawInputBackend` using Win32 `SendInput` (`KEYEVENTF_SCANCODE`, `KEYEVENTF_EXTENDEDKEY` for extended keys, relative `MOUSEEVENTF_MOVE` deltas, plus `PreLeaseModifierGuard` snapshotting/neutralizing `CapsLock`/`NumLock`/`Alt`/`Shift`/IME and restoring on release). Keep `WindowsRawBackend` (`PostMessageW`) available for background-message profiles and keep `MockRawBackend` deterministic for offline tests.
  3. `keybind_import.rs`: read-only plain-text keybind importer starting with Minecraft `options.txt` (`key_key.*`) and Skyrim `ControlMap_Custom.txt`, mapping keys to logical action names.
  4. C# host call sites: add explicit opt-in `DesktopInputRuntime` binding factory for `JobDeckHost` production entry points while keeping offline/unscoped runs fail-closed (`Observe` default; never dispatch live input without explicit `Play` scope, focus, lease, and countdown).
- **Verification commands:**
  - `cargo test -p maelstrom-core -- kinematics`
  - `cargo test -p maelstrom-platform -- safe_input_actuator keybind_import`
  - `$env:DOTNET_PROCESSOR_COUNT='2'; dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter "FullyQualifiedName~JobDeckHost"`

### Slice `W1-4` — Core PLC Ladder Lift, PackML Dispatch, Safety Veto, Windowed Watchdog & ACH (`PROP-PLC-01` + `PROP-WATCHDOG-01`)
- **Owned files:**
  - `crates/maelstrom-core/src/ladder_logic.rs` (new — lifted from `maelstrom-w101`)
  - `crates/maelstrom-w101/src/spellbook_controller_schema.rs` (re-export core ladder types; zero breaking API changes)
  - `crates/maelstrom-core/src/dispatch_supervisor.rs`
  - `crates/maelstrom-core/src/safety_veto.rs`
  - `crates/maelstrom-core/src/windowed_watchdog.rs` (new)
  - `crates/maelstrom-core/src/ach_diagnosis.rs` (new)
  - `crates/maelstrom-core/src/lib.rs`
- **Changes:**
  1. **Lift PLC Ladder Logic into `maelstrom-core`:** Move `CompareOp`, `LadderContact`, `LadderCoil`, `RungEvaluationResult`, `LadderRung`, and the 3-Phase Scan (`InputImage → Logic → OutputImage`) evaluator + SFC action qualifiers (`N`, `P`, `L`, `D`, `S`, `R`) into `crates/maelstrom-core/src/ladder_logic.rs`. Re-export them in `maelstrom-w101` so `crates/maelstrom-ide/src/ladder_logic_inspector.rs` continues compiling cleanly and becomes reusable for any game.
  2. **PackML `Holding` vs `Suspending`:** Extend `DispatchState` in `dispatch_supervisor.rs` with `Holding` (internal fault: watchdog trip / snag / missed click) distinct from `ImplicitlyPaused` (`Suspending` external stall: loading / lag / focus lost), preserving `AGENTS.md` `NORMAL` vs `SAFE` resume rules.
  3. **Workspace Semantic Keep-Outs & Reversibility Veto:** Extend `SafetyVetoFilter` in `safety_veto.rs` to check workspace-supplied `keep_out_semantics` (fuzzy substring + fail-closed low-confidence option) and block `ReversibilityTier::Irreversible` actions lacking an explicit confirmation token.
  4. **Windowed Watchdog & Circuit Breaker (`windowed_watchdog.rs`):** Track both `min_duration_ms` (suspiciously fast skipped screen / dropped click) and `max_duration_ms` (hang), using `GameplayPauseClock` proper time so loading screens do not falsely trip watchdogs, plus 3-strike `Closed | Open | HalfOpen` Circuit Breakers.
  5. **ACH Failure Matrix (`ach_diagnosis.rs`):** Sub-millisecond deterministic matrix scoring competing failure causes (`H1` geometry snag, `H2` network lag, `H3` unexpected modal/focus theft, `H4` target despawned/already done) against `FlowROI`, `WindowFocus`, `state_hash`, and `AudioCue`, mapping cleanly onto `PredictionFailureCause` (`predictive_rollout.rs`).
- **Verification commands:**
  - `cargo test -p maelstrom-core -p maelstrom-w101 -p maelstrom-ide`

### Slice `W1-5` — Scorecard Ablation, SPC Drift, Auto-AAR & Synthetic UI Fuzzer (`PROP-INVARIANT-01` + `PROP-SCORE-01`)
- **Owned files:**
  - `tools/replay_scorecard.py`
  - `tools/tests/test_replay_scorecard.py`
- **Changes:**
  1. Add `--ablate <feature>` option to compare baseline vs ablated metric deltas across the same replay corpus.
  2. Add rolling Statistical Process Control (SPC) baseline check flagging `> 3σ` Calibration Drift Warnings on OCR confidence, `FlowROI` magnitude, and latency.
  3. Add `--aar-out <path>` emitting a concise markdown After-Action Review (planned vs actual, ACH hypothesis, drift warnings, recommended fix) on watchdog trips.
  4. Add offline synthetic UI/perturbation fixture tests (DPI 100%→150%, aspect 16:9→21:9→4:3, brightness/vignette tint, dropped frames, ±3 px ROI jitter).
- **Verification commands:**
  - `python -m unittest discover -s tools/tests -p test_replay_scorecard.py`
  - `python -m compileall -q tools/replay_scorecard.py tools/tests/test_replay_scorecard.py`

### Slice `W1-6` — CI Gate Audit & FFI ABI Export Parity (`PROP-GOV-01` + `PROP-ABI-GATE-01`)
- **Owned files:**
  - `tools/check_ffi_abi.py` (new stdlib checker)
  - `tools/tests/test_check_ffi_abi.py` (new stdlib test)
  - `tools/local_gate.py`
  - `.github/workflows/ci.yml`
- **Changes:**
  1. Add `tools/check_ffi_abi.py` verifying every `[DllImport("maelstrom_ffi", ...)]` entry point in `ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromRustBridge.cs` exists as a matching `pub unsafe extern "C" fn` in `crates/maelstrom-ffi/src/lib.rs` (zero silent ABI drift).
  2. Hook `check_ffi_abi.py` into `tools/local_gate.py` when FFI or `MaelstromRustBridge.cs` changes.
  3. Add `python tools/local_gate.py --audit` (or advisory stamp audit matching branch rules) and `python tools/check_ffi_abi.py` to `.github/workflows/ci.yml`.
- **Verification commands:**
  - `python tools/check_ffi_abi.py`
  - `python -m unittest discover -s tools/tests -p test_check_ffi_abi.py`
  - `python tools/local_gate.py --head --full`

---

## 3. Definition of Done for Wave 1

- All 6 slices landed as separate, `Local-Gate:`-stamped commits on the branch.
- Zero new production dependencies added to `Cargo.toml` or `.csproj`.
- No live game process attached or desktop input dispatched during offline verification.
- `python tools/local_gate.py --head --full` passes cleanly (Rust workspace tests, .NET release build + tests with `-warnaserror`, Python tests, project board, claims, response format, encoding, and FFI ABI check).
- `docs/coordination/PROPOSED_CHANGES.md` updated with exact commit SHAs for completed Wave 1 slices.
