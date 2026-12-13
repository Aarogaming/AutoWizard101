# System Qualification & Verification Specification (SQVS)

**Project:** Maelstrom & Marionette Player-Emulation and Desktop Automation Studio  
**Document Type:** End-to-End Requirements, Operational Definitions, and Executable Verification Matrix (`PROP-SQVS-QUALIFICATION-01`)  
**Canonical Runtime:** Pure-Rust Workspace (`maelstrom-core`, `maelstrom-reflex`, `maelstrom-platform`, `maelstrom-ide`, `maelstrom-navigation`, `xtask`), `.mpck` Evidence-Bound Telemetry

---

## 1. Core Operational Definitions

### 1.1 Player Emulation (`RealityMode::EmbodiedAvatar` & `DiegeticInterface`)

**Player Emulation** is the closed-loop, egocentric inhabitation of an interactive virtual avatar or game client through human-equivalent sensory and kinetic channels, governed by bounded cognition, somatic physics, and verifiable state postconditions.

A qualified **Player-Emulation System** operates under four invariants:

1. **Egocentric Grounding (The Umwelt):** Translates external pixels/audio (`Maelstrom` surface plane) and authorized read-only internal telemetry (`Marionette` process plane) into body-relative polar vectors, homeostatic vitals, and efference-copy agency checks rather than brittle raw desktop `(X, Y)` screen coordinates.
2. **Somatic & Behavioral Fidelity (Digital Twin Baseline):** Acts through humanized kinetic envelopes (`MinimumJerkGenerator`, Fitts's Law cursor trajectories, realistic saccade latencies, frame-sampled key dwell `hold_ms`, and `human_pace.rs` inter-action quartiles), modulated dynamically by `ValenceState` and `cyborg_optimization_blend`.
3. **Closed-Loop Agency Verification:** Pairs every emitted affordance or action chunk with a fresh post-dispatch observation (`grab_fresh_frame_with_timeout` + engine grader / `PostconditionSpec`). If actuation fails to produce the predicted sensory/state delta, the host registers an immediate efference-copy discrepancy rather than advancing open-loop.
4. **Epistemic & Intrusiveness Containment:** Enforces per-workspace `MarionetteDetent` (`0: OffSurfaceOnly` default; Stage-0 kernel anti-cheat signatures hard-clamp `max_allowed_detent = 0`) and `OnboardPermissionMode` (`Observe` vs `Calibrate` vs `Play`), degrading cleanly from memory reads to surface pixel/flow estimation without breaking card logic.

### 1.2 Desktop Use (`RealityMode::DesktopMetaSpace`)

**Desktop Use** is the deterministic, focus-multiplexed operation of non-embodied 2D operating-system environments, engineering applications, and multi-window workflows over a structured UI affordance graph:

1. **Topological UI & UIA Grounding:** Navigates windows via normalized client-rect ratios (`0.0..1.0`) combining `desktop_uia.rs`, `ocr_words.rs` / `font_bootstrap.rs`, and `menu_controls.rs` structural neighbors so workflows survive DPI scaling and window resizing.
2. **Focus-Multiplexed Co-Habitation (`FocusMux`):** Coexists with a live human operator via semi-permeable Tactical Glass (`WS_EX_NOACTIVATE`, `WDA_EXCLUDEFROMCAPTURE`) and `< 5 ms` `WH_KEYBOARD_LL` / `WH_MOUSE_LL` (`MAELSTROM_LL_EXEMPT_TAG`) hardware preemption.
3. **Transactional State & `KeepOut` Safety:** Blocks destructive, purchase, volume, and multiplayer mutations fail-closed via `ReversibilityTier` and `keep_out_semantics`, requiring `ConfirmCheck` postconditions on every state transition.
4. **Single-Host Cross-Plane Continuity:** Transitions cleanly between `DesktopMetaSpace`, `DiegeticInterface`, and `EmbodiedAvatar` under one `DurableOperationScheduler` and single `UserInputLease`.

---

## 2. End-to-End Executable Qualification Matrix (`Gates A-F`)

Every gate below binds to an automated test, `cargo xtask` check, or host receipt in `docs/coordination/LIVE_QUALIFICATION_RECORD.md`. *Source exists, offline test passed, installed, and live-qualified remain strictly distinct facts.*

**Naming disambiguation:** these `Gate A–F` identifiers are **SQVS engineering qualification gates**. They are distinct from the Wizard101 gameplay `Gate A–D` suites in [LIVE_QUALIFICATION_PLAYBOOK.md](coordination/LIVE_QUALIFICATION_PLAYBOOK.md) §3. The `[x]` marks below record offline-bound implementations, not live qualification.

### Gate A: Process Isolation, OS Envelope & Safety Interlocks
- [x] **A1. Single Authoritative Input Owner:** Exclusive OS byte-0 `UserInputLease` / `OsGameInputLease` (`user_input_lease.rs`, `deck_pipe_server.rs`); verified by `shared_user_lease_blocks_cross_data_dir_hosts_and_detects_user_recovery_notice`.
- [x] **A2. Global `Escape` / `F12` Hardware Teardown:** `LlHookSharedState` (`ll_input_hooks.rs`) and `"boss-key-f12"` release all held inputs, drop the input lease, and latch permanent hold (`dispatch_supervisor::tests::test_hard_stop_cannot_be_cleared_by_resume_or_observe`).
- [x] **A3. `MarionetteDetent` & `Observe` Zero-Input Floor:** `OnboardPermissionMode::Observe` dispatches zero OS input; `Detent 0` opens zero process memory handles (`negative_contract_invariants.rs`, `permission_floor.rs`).
- [x] **A4. Privilege, SHA-256 Pin & Anti-Cheat Pre-Check:** Stage-0 `engine_profiler.rs` + `client_probe.rs` + `win_edge_guards.rs` verify UIPI elevation, cached full-file `.exe` SHA-256 build pin, and anti-cheat `Detent 0` clamping prior to attachment.
- [x] **A5. Capture Cloaking & Client-Rect Clipping:** `overlay_window.rs` (`WDA_EXCLUDEFROMCAPTURE`) and `safe_input_actuator.rs` (`CursorLockGuard` + foreground verification).
- [x] **A6. Egress & Privacy Air-Gap Lock:** `privacy_gate.rs` (`EgressPolicy::LocalOnly`, `ContentGateMode::SfwStrict`) + `repro_bundle.rs` PII/path redaction.

### Gate B: Autonomous Onboarding & Self-Calibration (`OnboardingFSM`)
- [x] **B1. Cold-Disk Static Priming:** Read-only `engine_profiler.rs` + `keybind_import.rs` + `minecraft_save.rs` seed `TrustLevel::ExternalPrior` candidates without mutating installed game files.
- [x] **B2. Read/Adapt-First Surface, Scale & Font Discovery:** `hud_scale.rs`, `font_bootstrap.rs`, `ocr_words.rs`, and `menu_controls.rs` adapt to actual rendered GUI scale and pixel fonts without touching user `.ini` settings.
- [x] **B3. Spawn & Reality-Mode Transition:** Cursor-lock + zero-motion HUD reference (`adapter_sensors.rs` `SlotRowEvidence`, `hud_discovery.rs`) separate `DiegeticInterface` menus from `EmbodiedAvatar` gameplay (`500 ms` reference expiry).
- [x] **B4. Closed-Loop Somatic Calibration (`Calibrate` Tier):** Host-native `"run-card"` / `"autocalibrate-step"` (`calibration_runner.rs`, `flow_kinematics.rs`, `autocalibrate.rs`) calibrates `ControlTopology`, `rad_per_mouse_count`, `stopping_slip_ratio`, and promotes bindings to `Verified` after `3` consecutive measured passes (`CalibrationTally`).
- [x] **B5. Spatial Pose & Guarded Step Bootstrapping:** `nav_controller.rs`, `position_hud.rs`, and `flow_kinematics::evaluate_drop_ahead_cliff_bgra` veto falls, lava, void drops, and snags.

### Gate C: Multi-Modal Perception & Egocentric Grounding
- [x] **C1. Monotonic Frame & Clock Synchronization:** `RustJobDeckHost` monotonic `host_clock_ms` / `host_clock_us`, `grab_fresh_frame_with_timeout`, and `RESIDENT_VITALS_CARRY_MS` (`5,000 ms` dual-clock expiry).
- [x] **C2. QoS Anytime Budget & Foveated Throttling:** `AnytimeTickBudget` (`anytime_budget.rs`), `FoveatedSensorSupervisor` (`DeltaVisionGater`), and `< 10 us` `has_ocr_candidate_ink` pre-gate (`winrt_ocr.rs`).
- [x] **C3. Dual-Plane Degradation Continuity:** `ShadowEcsWorld` (`native_lexicon.rs`) + `HostAttachmentLifecycle` degrade cleanly to surface sensors or `NeedsRecheck` when Marionette memory is absent.
- [x] **C4. Perturbation & Scale Invariance:** `roi_perturbation.rs` (`min_mask_iou >= 0.85`, HDR tonemap, `1x..4x` GUI resampling) + `hud_scale.rs`.
- [x] **C5. Multi-Radix & Phantom Retina Reconstruction:** `multi_radix_frame.rs` + `metabolic_refinery.rs` reconstruction-loss check.

### Gate D: Dual-Mode Logic, Governor & Actuation
- [x] **D1. Unified Ladder/Card AST & GlassBox Ratchet:** `ladder_logic.rs` + `game_card.rs` + `kernel_property_invariants.rs` (1,792 seeded trials) + `cargo xtask verify-glassbox` (`0` `unwrap_expect`, `0` undocumented `unsafe`, shrinking `RETIRING_ACTUATING_EXAMPLES`).
- [x] **D2. Hysteresis & Anti-Thrash Discipline:** `signal_cv.rs` (`HysteresisMonitor` deadband + allostasis) + `windowed_watchdog.rs` 3-strike circuit breaker.
- [x] **D3. `FocusMux` Preemption & Guarded Auto-Resume:** `focus_mux.rs` + `dispatch_supervisor.rs` (60s wait-for-focus + 3s quiet countdown + `< 10 ms` mid-hold dwell abort).
- [x] **D4. Homeostatic Valence & Governor Modulation:** `gamer_cognition.rs` (`TimeToFailure` 4-tier triage + `ValenceState` -> `GovernorFrame`).
- [x] **D5. Efference-Copy Agency & Backward Markov Veto:** `gamer_cognition.rs` (`agency_discrepancy`) + `markov_troubleshooter.rs` (`< 1 ms` Bellman backward absorbing-fault propagation $H(S)$).

### Gate E: Digital Twin Fidelity & Persona Composability
- [x] **E1-E4. 3-Layer Digital Twin (`digital_twin.rs`):** `SomaticTwinParams` + `IntentAllocation` Role Mask + `cyborg_optimization_blend`, `DeltaTwin` shadow-prediction divergence flagging, and foveal/fidget/memory-decay naturalism.

### Gate F: Reentrant Cognition, Steward & Fractional Refinery
- [x] **F1-F5. Steward, Traits, Refinery & Replay Scorecard (`steward_provider.rs`, `epigenetic_traits.rs`, `metabolic_refinery.rs`, `replay_scorecard.rs`):** 3-locality contract-gated Steward with `RefusalTrap` + GBNF transducer, single-pass `RefineryYield` disk reclamation, and CI `cargo xtask check` scorecard promotion gate.

---

## 3. System Qualifications & Considerations Form (`SQCF`)

```markdown
# MAELSTROM STUDIO — QUALIFICATION & COMMISSIONING RECORD
Document ID: SQCF-<SLUG>-<YYYYMMDD>    Date: YYYY-MM-DD
Operator / Architect: _______________  Engine Commit (Local-Gate): __________

SECTION 1: TARGET & WORKSPACE CLASSIFICATION
- Target Executable & SHA-256 : _____________________________________________
- Primary Operating Plane     : [ ] EmbodiedAvatar  [ ] DiegeticInterface  [ ] DesktopMetaSpace
- Detected Engine & AC Status : Engine: ___________  Anti-Cheat: ____________
- Authorized Detent Ceiling   : [ ] 0:OffSurfaceOnly [ ] 1:PassiveRead [ ] 2:ReviewedClient
- Permission & Egress Policy  : Mode: [ ] Observe [ ] Calibrate [ ] Play | Egress: LocalOnly

SECTION 2: OS ENVELOPE, CAPTURE & ACTUATION
- Window & Scale Verification : Client Size: _____x_____  Measured HUD Scale: ___
- Capture & Audio Baseline    : WGC Fresh-Frame Verified: [ ]  WASAPI Floor: _____ dBFS
- Host Execution Path         : Resident `--serve-pipe --with-ll-hooks` (0 standalone scripts)

SECTION 3: SOMATIC, HUD, FONT & MARKOV CALIBRATION
- Control Topology            : [ ] GazeLock3D [ ] RmbOrbit [ ] TankTurn [ ] ClickToMove [ ] Cursor2D
- Rotational & Slip Kinematics: Yaw: _____ rad/px  Pitch: _____ rad/px  Slip Ratio: _____
- Discovered HUD & Font Atlas : Widgets: ______________  Glyph Clusters Locked: _____
- Markov Troubleshooter Arena : Canonical States: _____  Verified Rungs Crystallized: _____

SECTION 4: FAULT-INJECTION & CLEANUP SIGN-OFF
1. Escape / F12 Hard-Stop & Key Release (< 32 ms) : [ ] PASS / FAIL  Ref: ____________
2. Detent Ceiling & Zero-Leak Handle Check        : [ ] PASS / FAIL  Ref: ____________
3. Phase Gate Negative Control (Main Menu = Unk)  : [ ] PASS / FAIL  Ref: ____________
4. 3-Pass Calibrate Promotion & Cleanup Verify    : [ ] PASS / FAIL  Ref: ____________
5. Stall Repro Export / Efference Snag Veto       : [ ] PASS / FAIL  Ref: ____________

QUALIFICATION VERDICT:
[ ] OBSERVE / CO-PILOT ONLY   [ ] CALIBRATE / CANARY   [ ] PLAY PRODUCTION QUALIFIED
```

---

## 4. Operational Risk & Edge-Case Mitigations

| Domain | Failure Mode | Enforced Architectural Mitigation |
| --- | --- | --- |
| **1. Destructive UI Irreversibility** | Misclassified click hits *Delete World*, *Store*, *Realms*, or *Volume*. | `calibration_runner::is_prohibited_menu_label` + `keep_out_semantics` block prohibited tokens fail-closed before dispatch. |
| **2. Stale Capture Pool Grading** | Leftover WGC pool frame makes a 1s walk off a ledge grade as zero motion. | `WgcWindowCapturer::grab_fresh_frame_with_timeout` drains queued frames first; `drop_ahead_cliff_check` + `Sneak` guard steps. |
| **3. Lighting / Shader Drift** | Day/night cycle or menu panorama fools static RGB bar gauges. | `SlotRowEvidence` 500 ms gameplay phase gate + local gradient/edge kinematics (`flow_kinematics.rs`) + active motion HUD segmentation. |
| **4. Variable FPS & Frame-Sampled Taps** | `0 ms` key tap dropped by 30–60 FPS game loop. | `dispatch_manifest_action_for_mode_with_hold` enforces frame-spanning `hold_ms` (`75–200 ms`) with `<= 10 ms` takeover abort polling. |
| **5. Goodhart Reward Farming** | Agent loops chest open/close to farm synthetic reward. | `MarkovTroubleshooter` propagates absorbing sub-goal yield with loop decay (`CountMinSketch4x256` cycle breaker). |
| **6. Anti-Cheat & File Integrity** | Opening memory handle on kernel-AC title or patching game `.ini`. | Stage-0 anti-cheat scan hard-clamps `Detent 0`; installed game files stay strictly read-only (`AGENTS.md`). |
