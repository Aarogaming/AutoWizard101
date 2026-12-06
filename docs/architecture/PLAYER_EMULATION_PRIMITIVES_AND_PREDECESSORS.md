# Universal Player Emulation Primitives, Cross-Domain Predecessors & HMI Architecture

> Status: Living architecture & proposal synthesis (linked to [PROPOSED_CHANGES.md](../coordination/PROPOSED_CHANGES.md)). Nothing here grants live execution authority or bypasses per-run target identity, lease ownership, or cleanup verification.

---

## 1. Universal Control Primitives

Across desktop automation, turn-based RPGs (*Wizard101*), 3D sandboxes (*Minecraft*), open-world RPGs (*Skyrim*, *Fallout: New Vegas*), and arcade/action titles (*DodgeTheCreeps*), player emulation reduces to three primitive layers:

### Actuation Primitives (The Muscle)
1. **Cursor-Space Targeting (`Move2D` / `Click` / `Drag`)**: Absolute `(x, y)` positioning and interaction.
2. **Angular Servoing (`SteerDelta`)**: Relative `(dx, dy)` mouse deltas or turn-key PWM to align a 3D camera or crosshair.
3. **Vector Locomotion (`Drive`)**: Directional holds (`WASD`), sprint/crouch modifiers, jump, and strafe.
4. **Discrete Triggering (`Tap` / `Hold` / `Chord`)**: Single presses, timed holds, and modifier combos.
5. **Pointer-Lock Mode Guard (`AbsoluteCursor` vs `RelativeMouse`)**: Before dispatching `Move2D` or `SteerDelta`, the actuator verifies whether the target window owns cursor capture (`ClipCursor` / center-pinned mouse) so 2D clicks never spin a 3D camera (`PROP-EMULATION-01`).

### Perception Primitives (The Senses)
6. **Scale-Aware Normalized Meters (`MeterROI`)**: Reading a continuous `[0.0, 1.0]` fill ratio through `MaelstromRoiSpec` (`proportional`, `height-ratio`, `fit-aspect`, `minecraft-gui`).
7. **Template / State Matching (`StateROI`)**: Binary or categorical checks on a crop (cooldowns, modals, loading screens).
8. **Structured Text Extraction (`OcrROI`)**: Extracting coordinates, dialogue, quest objectives, or desktop UI labels.
9. **Spatial Motion Proxy (`FlowROI`)**: Sparse optical flow / frame-delta tracking to verify commanded movement produces displacement (`PROP-DRIVE-01`).
10. **Acoustic Reflex (`AudioCue`)**: WASAPI process audio spectral/amplitude cues (fishing bobbers, combat chimes, OS notifications).

### Control-Flow Primitives (The Nervous System)
11. **Closed-Loop Servo**: Actuate continuously until `error < deadband` (`MaelstromNavigation` `PurePursuit` + `PROP-STEER-01`).
12. **Post-Condition Commit**: Never assume an input landed — verify a state delta within `T` ms or retry (`SchedulerActuationSeam`).
13. **Watchdog & Preemption**: Bounded timers (`max_duration_ms`, `max_recoveries`) and priority interrupt preemption (`OperationScheduler`, `MaelstromHostLifecycle`, `PROP-WATCHDOG-01`).

---

## 2. Implemented Skeletonized Adapter & Scaling Baseline

The following pieces are already committed on `maelstrom/rust-architecture-v1` (through `3d143e5f`):

- **Declarative Adapter Skeleton** ([GameAdapterSkeleton.cs](../../ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs)): Loads `manifest.json`, `hud-calib.json`, and `decks.json` without game-specific C# code; exposes `PinRoi`, `PinSensor`, `PinAction`, `PromoteAction`, `PinDeck`, `EvaluateFrame`, `AttachToHost`, and `BuildJobRoutines`.
- **Auto-Discovery & Self-Introspection** ([GameAdapterRegistry.cs](../../ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterRegistry.cs), [JobDeckHost.cs](../../ProjectMaelstrom/ProjectMaelstrom/Utilities/JobDeckHost.cs), [maelstrom_mcp_server.py](../../tools/maelstrom_mcp_server.py)): `adapter-list`, `adapter-inspect`, `adapter-select` (which materializes `decks.json` into `JobDeckService`), `adapter-pin-*`, `adapter-promote-action`, `adapter-test-sensor`, and `system-introspect`.
- **Visual Pinning Workbench** ([AdapterSkeletonForm.cs](../../ProjectMaelstrom/ProjectMaelstrom/AdapterSkeletonForm.cs)): Drag-select normalized ROIs on PNG frames, preview `MaelstromDesktopSensors`, and pin/promote bindings.
- **Resolution & UI-Scale Resolution** (`MaelstromRoiSpec` in [MaelstromDesktopSensors.cs](../../ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromDesktopSensors.cs)):
  - `proportional`: flat `[0..1]` rects (existing W101 & Dodge calibrations unchanged).
  - `height-ratio`: corner/edge scaling by `height / referenceHeight` for `16:9` vs `3:2` aspect-ratio stability (W101).
  - `fit-aspect`: uniform `min(w / refW, h / refH)` scaling (Godot `DodgeTheCreeps`).
  - `minecraft-gui`: integer GUI scale `clamp(explicit ?? floor(min(w/320, h/240)), 1, 4)` anchored to `bottom-center` / `center` ([games/minecraft/hud-calib.json](../../games/minecraft/hud-calib.json)).

---

## 3. High-Leverage Cross-Domain Predecessors & Open Proposals

| Domain | Predecessor / Pattern | Maelstrom Integration / Proposal |
| --- | --- | --- |
| **Desktop & GUI Grounding** | `OmniParser`, `UI-TARS`, `UFO²` (Hybrid UIA + Vision), `OpenAdapt` | `GameAdapterSkeleton` + `PROP-SENSOR-DEFAULT-01` (Windows OCR + `PP-OCRv5` via Rust `ort` + `TryFindTemplateBgra`) + `PROP-UIA-DESKTOP-01` + `PROP-UI-TX-01` + `PROP-DISTILL-01` |
| **Gaming & Skill Distillation** | `Voyager` (curriculum + skill library), `MineDojo`, `Baritone`, `Recast Navigation` | `Candidate -> Verified` promotion in `GameAdapterSkeleton`; future 3D navmesh / voxel cost-aware routing |
| **Robotics & UAVs** | `BehaviorTree.CPP`, `ROS 2 Nav2`, `PX4` failsafe/offboard, `dVRK` virtual fixtures | `SubDeckOperation` + `MaelstromDataHub`, `GameInputLease`, `SAFE`/`NORMAL` takeover, `PROP-EMULATION-01` (Fitts's-law actuator profiles + keep-out envelopes) |
| **Auto-Targeting & Tracking** | `ByteTrack` + Constant-Velocity Kalman Filter | `PROP-TRACK-01`: smooths detections & compensates 1–2 frames of capture-to-input latency |
| **Large-Scale Map Routing** | `Valhalla` dynamic edge costing, `OSRM` Contraction Hierarchies | `PROP-COSTING-01`: soft runtime edge penalties (mob density, snag count) over `WorldTopologyPack` & `costmap.rs` |
| **Verification & Invariants** | `proptest` (Rust), `Hypothesis` (Python), golden-trace perturbation replay | `PROP-INVARIANT-01`: property-based invariant fuzzing & synthetic frame/latency perturbation replay |
| **VLM Splitting & Distillation** | `SmolVLA`, `Octo`, `InternVLA-M1` (grounding -> action), `MolmoAct 2`, Action Chunking | `PROP-WATCHDOG-01` + `PROP-NEURAL-VLM-01` (event-triggered card selection only) + `PROP-NEURAL-POLICY-01` (chunked student policies) |
| **Offline Knowledge Prep** | `Local Deep Research`, `GPT Researcher` (MCP) | `PROP-KNOWLEDGE-INGEST-01`: strictly offline wiki/guide compilation into `games/<id>/` JSON packs (never live) |
| **Shared-Autonomy & Audio** | `PX4` Offboard/Override, WASAPI spectral/MFCC sonar | `PROP-COPILOT-01` (`Observe` < `CoPilot` < `Play`) + `PROP-SHADOW-01` (disagreement bookmarking) + `PROP-AUDIO-REFLEX-01` (100–300 ms pre-visual cues) |
| **Neuroscience, HIL & Hashing** | Minimum-Jerk kinematics, Active Inference, HIL Gremlin, edge-grid pHash | `PROP-EMULATION-01` (MJT trajectories), `PROP-ACTIVE-INF-01` (bounded context-acquisition probes), `PROP-INVARIANT-01` (Live Gremlin), `PROP-STATEHASH-01` (<1 ms off-graph freeze) |

### Open-Source Triage Rule
- **Runtime Hot Path**: Keep strictly deterministic (`MaelstromNavigation`, `MaelstromRoiSpec`, classic `PP-OCRv5` via `ort`, Windows OCR/UIA, Kalman/`ByteTrack`, `audio_cue.rs`).
- **Skip for Live Runtime**: Heavy document-VLM OCR (`GLM-OCR`, `DeepSeek-OCR 2`, `olmOCR 2`, `Docling`, `Marker`) and external super-agent harnesses (`Agent S3`, `CUA`, `DeerFlow 2.0`, `deepagents`, `STORM`).

### Why Deterministic Core + Event-Triggered VLM Beats Pure-VLM Loops
- On **OSWorld 2.0** (long-horizon ~1.6-hour workflows), binary completion remains ~44% even for frontier models due to compounding step errors.
- On **LIBERO-PRO**, >90% pure-VLA models collapse to **0.0%** under environment/initial-state perturbations.
- Keeping **System 1** deterministic (Rust navigation/steering/evaluators + verified `SubDeck` post-conditions) and waking **System 2** (compact VLM) only when `CardWatchdog` trips directly targets this reliability gap.

---

## 4. Target Game Training Curriculum, Rollout Order & Boundaries

1. **5-Tier Training Curriculum (Single-Player / Local / Resettable First)**:
   1. **Micro-Benchmarks — Desktop & Godot (`DodgeTheCreeps`)**: zero anti-cheat, instant reset, `fit-aspect` scaling, `AbsoluteCursor`, hybrid UIA + OCR.
   2. **3D Steering & Ground-Truth Oracle — *Minecraft Bedrock* (Local BDS)**: `minecraft-gui` scaling, `RelativeMouse` 3D servo + `AbsoluteCursor` inventory, `PROP-DRIVE-01` optical-flow stagnation, local server oracle.
   3. **Macro UI & Delayed-Causal Strategy — *Tropico 6* (or *Factorio*/*RimWorld*)**: zero avatar steering; camera panning, nested `PROP-UI-TX-01` modal dialogs, dense `OcrROI` tables, Tier-3 VLM planning, and **two-stage verification** (immediate placement post-condition vs delayed macro KPI trend).
   4. **Open-World Hybrid — *Skyrim* / *Fallout: New Vegas***: offline Creation Engine with console-command state resets (`coc`, `tgm`, `tai`), 3D navmeshes, `ByteTrack` moving targets, dialogue/barter menus.
   5. **Minimal-HUD Unstructured Survival — *The Long Dark* / *Subnautica* (Safe Offline Proxy for *The Isle*)**: no minimap, heavy foliage/fog occlusion, `AudioCue` reflexes, and non-holonomic `turn_radius` steering (`PROP-STEER-01`) without anti-cheat risk.
   6. **Scoped Legacy & High-Restriction Targets**: *Wizard101* (scoped read-only client exception under single-owner lease), then anti-cheat-gated titles (*Combat Arms*, *The Isle* private/no-anticheat only) last and strictly via external UI-only observation + OS input.
2. **Do-Not-Test Guardrails**:
   - **Never test on live/official kernel anti-cheat servers** (Vanguard, EAC, BattlEye, Ricochet) or always-online live-service games outside the scoped W101 exception.
   - Avoid overlay/DXGI-hostile clients and pure-RNG zero-feedback loops during primitive training.
3. **Network Observability Boundary**:
   - ARP spoofing, MITM traffic rewriting, credential harvesting, and packet injection/replay are **excluded**.
   - Passive, read-only capture decoding (`Wireshark`/`Npcap` offline captures, declarative binary schemas via `Kaitai Struct`) and passive standard shared-memory telemetry (e.g., **MumbleLink** when natively exposed) are permitted strictly for offline research or owner-scoped zero-injection diagnostics (`PROP-ORACLE-01`).

---

## 5. Production Hardening & Glass-Box Governance

- **Glass-Box PLC Cards (`PROP-PLC-01`)**: Every Job Card is composed strictly of inspectable Contacts (facts + `PROP-HYSTERESIS-01`), Coils (`Verified` `GameAdapterSkeleton` actions or `SubDeck`s), Timers/Watchdogs, Lease Interlocks, and Post-Condition `Verify` assertions—with Steward 5W1H+BDA diagnostics for every rung.
- **Windows 11 Edge Cases (`PROP-WIN-EDGE-01`)**: Detect per-monitor HDR (`FP16` → SDR tonemap), target-process elevation (UIPI check at attach time), and D3D11 device-lost/resize recovery alongside `PerMonitorV2` and `MaelstromRoiSpec`.
- **Supply Chain & `unsafe` Quarantine (`PROP-SUPPLY-01`, `PROP-ABI-GATE-01`)**: `#![forbid(unsafe_code)]` on pure-logic crates (`maelstrom-core`, `MaelstromNavigation`), `cargo-deny`/`cargo-audit` in CI, `models.lock.json` (SHA-256) outside git, and automated FFI/schema parity checks.
- **Long-Horizon Reliability & Security (`PROP-SOAK-01`, `PROP-SEC-01`)**: Panic-safe key-release `Drop` guard, 30–60 s flight-recorder ring buffer, 4–8 hr handle/RSS soak tests, `#[serde(deny_unknown_fields)]`, OCR-to-shell/path isolation, and target-window-only default capture with local replay retention.

---

## 6. M2M / H2M Consolidation & Rust Studio UI (Strangler-Fig Path)

- **3-Lane M2M Split (`PROP-M2M-BUS-01`)**:
  1. *Kinetic Bus*: in-process wait-free/lock-free (`rtrb` + `ArcSwap`) inside `crates/maelstrom-reflex` for 60 Hz frames, steering, and `GameInputLease`.
  2. *Sidecar & Replay Bus*: versioned binary named-pipe/mmap transport (`interprocess` / `rkyv`) for offline replay scoring, optional Python `wizwalker` sidecar (`w101_ui_tree.py`), and VLM/ONNX workers.
  3. *Agentic Bus*: native Rust MCP (`rmcp`) replacing the Python-to-named-pipe hop while keeping `tools/local_gate.py` in Python.
- **H2M Rust Studio IDE & Overlay (`PROP-RUST-UI-01`)**: Promote `crates/maelstrom-ide` (`eframe` + `egui_tiles`) into a 4-zone dockable Studio + transparent HUD overlay—initially wired to `JobDeckHost` over named pipes, then consolidating `OperationScheduler` and `GameAdapterRegistry` into Rust before retiring WinForms.

---

## 7. Cyber-Physical Control, Belief & Causal Memory Stack

Treating Maelstrom as a real-time, partially observable cyber-physical system yields a clean 5-layer stack:
- **State Estimation (`PROP-BELIEF-01`)**: EnKF-style Belief State (`estimate + covariance/entropy`) fusing sparse `OcrROI`/`MeterROI`/`FlowROI`/`AudioCue` reads with dead-reckoning variance.
- **Post-Condition & Anomaly (`PROP-STATEHASH-01`, `PROP-JEPA-01`)**: <1 ms structural edge-grid hashing now; language-less JEPA latent prediction ($\hat{s}_{t+1} = f_\theta(s_t, a_t)$) long-term on recorded replays.
- **Failure Diagnosis (`PROP-ACH-01`)**: <1 ms Analysis of Competing Hypotheses matrix ($H_1$–$H_4$) eliminating wrong causes before recovery or VLM escalation.
- **Safety / Preemption (`PROP-SIMPLEX-01`)**: NASA Simplex Decision Module keeping untrusted neural/VLM proposals inside a verified recovery envelope.
- **Planning & Epistemic Actions (`PROP-DAG-RAG-01`, `PROP-ACTIVE-INF-01`)**: Deterministic backward solve over a typed Causal DAG (`Precondition -> Card -> Postcondition`) + POMDP Value-of-Information probes before irreversible actions.

---

## 8. Harness Primitives: Context, Intent, Priorities & Physical Laws

- **Harness > Model (`PROP-INTENT-01`, `PROP-DISTILL-01`)**: Keep `ContextSnapshot` quiet on success and rich on watchdog trips; hold `GoalIntent` across `Instant`-speed LIFO interrupts and `StateBasedAction` lease/kill-switch revocations; continually distill human demos, `PROP-SHADOW-01` disagreements, and VLM rescues into `decks.json` cards or offline student weights.
- **Physical & Biological Invariants (`PROP-PHYSICS-01`, `PROP-HYSTERESIS-01`, `PROP-COSTING-01`)**: Enforce typed spatial frames (`ScreenPx` → `WorldFrame`), separate Host Time from Simulation Proper Time across loading screens, clamp to per-workspace `PhysicsConstants` (p99 latency horizon, `px_per_deg`), use allostatic ($\Delta/\Delta t$) meter triggers, and shape routing via stigmergic impedance + Artificial Potential Fields.
- **Abuse-Resistant Verification (`PROP-SCORE-01`, `PROP-PLC-01`)**: Poka-Yoke typestate/schema checks (`watchdog_ms` + `postcondition` required), `--ablate` single-feature testing, and automated markdown AARs on watchdog trips.

---

## 9. Operational Readiness & Daily-Driver Gaps

- **Bundle Early (`PROP-INPUT-HYGIENE-01`, `PROP-SAFETY-REV-01`)**: Dual-dispatch hardware scan codes (`KEYEVENTF_SCANCODE` + `EXTENDEDKEY`) vs virtual keys, pre-lease modifier/IME sanitization, read-only keybind importers (`options.txt`, `ControlMap_Custom.txt`), `ReversibilityTier` (`Reversible | Costly | Irreversible`) confirmation gates, and hash-gated single-player `SaveSnapshotGuard`.
- **Pair with Default Sensors (`PROP-SENSOR-INVARIANT-01`)**: CIE Lab / HSV chroma ratios (`palette`) + normalized edge templates (`imageproc`) + multi-condition calibration fixtures (`normal`, `night_fog`, `low_hp_vignette`, `modded_ui`).
- **Defer to Multi-Game / Studio Phase (`PROP-LIFECYCLE-01`, `PROP-QOS-GOV-01`, `PROP-REPLAY-IDX-01`, `PROP-UX-ONBOARD-01`)**: `SessionAnchor` launcher/HWND/crash supervision, vendor-agnostic DXGI/PDH (+ optional NVML) GPU QoS governor with LAN offload, event-only GPU-encoded clips + SQLite WAL index (+ offline DuckDB), and the 4-step "5-Minute First-Win" onboarding wizard.

---

## 10. Irreducible Primitives, Self-Extending Foundry & Industrial Standards

- **The 4 Irreducible Primitives** (lens for post-brainstorm triage):
  1. *Perception*: `(value: f32 ∈ [0, 1], confidence: f32)`
  2. *World State*: fixed-width Bitset / Hypervector (`[u64; N]`)
  3. *Action*: bounded impulse `(ChannelId, Magnitude, Duration)` under `GameInputLease`
  4. *Knowledge*: causal triple `(PreState, Card, ExpectedDelta)`
- **Sandboxed Foundry (`PROP-PLUGIN-WASM-01`, `PROP-FOUNDRY-01`)**: 80% declarative workspace JSON + 20% `.wit`/`Extism` hot-loadable `.wasm` plugins quenched offline through `cargo component build` → `proptest` → `replay_scorecard.py` → explicit `Promote Verified`.
- **Signal Patching & Glass-Box ML (`PROP-CV-PATCH-01`)**: Eurorack `CV`/`Gate` pure-Rust DSP primitives (`SlewLimiter`, `Differentiator`, `Comparator`, `SampleAndHold`) + offline CPU Tsetlin Machine Boolean clause distillation into `decks.json` Contacts.
- **Industrial Automation & 5 Base UI Principles (`PROP-PACKML-01`, `PROP-CONTROL-PATTERN-01`, `PROP-SCORE-01`, `PROP-BELIEF-01`)**: 7-state PackML lifecycle separating `Suspending` (external stall) from `Holding` (internal fault); 6 unified UIA/OPC-UA Control Patterns (`Invoke`, `Toggle`, `Value`, `RangeValue`, `Selection`, `Scroll`) with `ISA-88` Recipe-vs-Equipment separation; Soft Sensors; and >3σ SPC Calibration Drift Warnings.

---

## 11. PLC Scan Cycle, Durable Execution & Cross-Domain Engineering Lenses

- **Atomic Scan Cycle & Windowed Safety (`PROP-PLC-01`, `PROP-WATCHDOG-01`)**: Strict `IEC 61131-3` 3-Phase Scan (`Input Image Table → Logic → Atomic Output Image`), SFC Action Qualifiers (`N`, `P`, `L`, `D`, `S`/`R`), hardware-style **Windowed Watchdogs** (`min_ms` + `max_ms`), and 3-strike Circuit Breakers (`Closed`/`Open`/`Half-Open`).
- **Calendar & Durable Execution (`PROP-DURABLE-SCHED-01`)**: `RRULE` + quiet windows, Quartz Misfire Policies (`Skip | FireNow | Coalesce`), Earliest Deadline First (EDF), Top-Half/Bottom-Half ISR separation, and Temporal-style deterministic Workflow replay separated from side-effecting Activities (never `schtasks`).
- **Unifying Cross-Domain Lens**: Separate the fast, event-driven, zero-allocation physical layer (OS syscall boundary, TCP AIMD input backpressure in `PROP-EMULATION-01`, HFT pre-actuation risk gate, EQS point scoring) from the slow semantic layer—and continuously "myelinate" verified slow discoveries down into fast deterministic `decks.json` IR or `.wasm` plugins, exposed in Studio via Command Palette (`Ctrl+Shift+P`) and non-destructive calibration layers (`PROP-RUST-UI-01`).

---

## 12. Storage Distillation Funnel & Dual-Axis Pack Versioning

- **Bytes Flow Up in Intelligence & Down in Size (`PROP-REPLAY-IDX-01`)**: 30–60 s RAM ring buffer (zero disk) → event-triggered `MCAP` + hardware `NVENC`/MFT flush (with Adaptive VFR / pHash-delta / ROI-only soak modes) → offline enrichment into `store/index.sqlite` + curated `LeRobot v3.0` (Parquet + MP4 shards) → 3-second pinned golden regression slices + hard per-workspace LRU quota (e.g., 5 GB).
- **Layered Game Packs & Dual-Axis Versioning (`PROP-ADAPTER-01`)**: Split shareable `skeleton/` (`hud-calib.json`, `decks.json`, `nav/`, optional `adapter.wasm`) from git-ignored `local-override.toml` (DPI, HDR, custom keybinds) and `store/`. Track `engine_compat` (SemVer) + read-only `game_build_fingerprint` so game patches automatically downgrade `Verified` cards to `NeedsRecheck` and trigger an SPC drift check.

---

## 13. Pure-Software "AI-Without-AI" Learning & Planning (`PROP-CLASSIC-ML-01`)

Keep credit assignment, uncertainty (`Yes/No/Maybe`), structural discovery, and planning in fast, zero-GPU, auditable Rust before ever waking a VLM:
- **Decision under Uncertainty**: Contextual Bandits (`LinUCB` / Thompson Sampling) for live recovery-card selection.
- **10k-Trial Offline Tuning**: `CMA-ES` + `MAP-Elites` specialist grids for PID gains, MJT durations, and ROI thresholds.
- **Structure & Skill Discovery**: Active Automata Learning ($L^*$) for minimal UI FSMs, `Sequitur`/`BPE` grammar compression over `InputRoll` to mine hierarchical `SubDeck`s, and Hoeffding Trees exporting readable `if/else` thresholds.
- **Combinatorial Planning**: Seeded MCTS (UCT) rollouts over the Causal DAG (`PROP-DAG-RAG-01`) for *Wizard101* combat and *Tropico* build orders.

---

## 14. The 5-Tier "Compiled Intelligence" Ladder (`PROP-ORGANELLE-01`)

Intelligence is allocated as a strict economic hierarchy where novel discoveries compile **downward** from slow generalists into fast reflexes:
- **Tier 0 (`<0.1 ms`):** Deterministic & Formal (PID, PackML, Simplex, `OxiZ` SMT invariant proofs).
- **Tier 1 (`0.5–5 ms`):** Symbolic & Search (`polyanya`, Causal DAG, MCTS, $L^*$).
- **Tier 2 (`0.1–2 ms`):** Statistical & Evolutionary (Bandits, EnKF, `CMA-ES`, Tsetlin, SPC).
- **Tier 3 (`2–15 ms`):** Compact Neural Organelles (1–10 MB `Burn`/`ort` Policy-Value nets for *W101* combat, Apache-2.0 `RF-DETR`, GNN nav scorers, Tabular GBDT/`TabPFN`, JEPA).
- **Tier 4 (`1–3 s`):** Local Multimodal Operator SLM (`3B–9B` fine-tuned on `rmcp` tool schemas) strictly for cold-start onboarding, unseen modal recovery, and offline Foundry synthesis.
- **3-Wave Execution:** Wave 1 (Tiers 0/1/3-OCR) → Wave 2 (Tier 2 CPU adaptation) → Wave 3 (Ubuntu/RTX `Burn` Offline Gym + Tier 4 Operator SLM).
- **Force Multipliers Folded In:** **Differential "Ghost Racing" Replay** (`PROP-SCORE-01`), **Active Foveated Capture / Attention Saccades** (`PROP-SENSOR-DEFAULT-01`), **Headless Synthetic UI Fuzzing** (`PROP-INVARIANT-01`), and a ~25-verb **Universal Player Vocabulary** (`PROP-CONTROL-PATTERN-01`).

---

## 15. Lazy-Grounding Skeleton, Reference Runbook & Opt-In Read-Only Telemetry

- **5-Block `Unbound` Skeleton (`PROP-ADAPTER-01`, `PROP-UX-ONBOARD-01`)**: Canonical JSON (`manifest.json`, optional TOML authoring frontend) organized into `identity`, `kinematics`, `safety_envelope` (fuzzy/fail-closed `keep_out_semantics`), phase-scoped `semantic_slots` (`Unbound → Provisional → Candidate → Crystallized`), and `extensions`.
- **Minecraft Reference Runbook**: Isolated workspace → Phase A Shadow Mode grounding (UIA/OCR + 1-shot VLM + monotonic bar-fill check + `Sequitur`) → Phase B sandbox $L^*$ probing → `Draft → Candidate → Verified` card promotion → Verified-only Deck composition behind 5 isolation walls.
- **Opt-In Read-Only Telemetry (`PROP-MEM-AUTO-01`)**: Default `allow_memory_telemetry = false` (UI-only). Strictly for authorized zero-anti-cheat single-player/local sandboxes (`PROCESS_VM_READ` only, zero writes/injection): Passive Pipes → Unity/Unreal Reflection → Shadow-Mode Differential AOB (2-launch verified) → graceful fallback to Vision.

---

## 16. Synthetic-IMU VIO, Physical Crossover & SFW-Gated Opt-In Sinks

- **Drone-Grade VIO & `MAVLink` Crossover (`PROP-VIO-SYNTH-01`)**: Treat `GameInputLease` outputs (`dx, dy`, `WASD`) as a **Synthetic IMU** fused with `FlowROI` via EKF; add insect-style left/right flow balancing (hallway centering) and divergence (time-to-contact); switch seamlessly from absolute pipes (`MumbleLink`/`bds-oracle`/`PROP-MEM-AUTO-01`) to VIO when telemetry drops. Keeping the HAL clean enables a future `maelstrom-io-mavlink` crate for physical rovers/drones.
- **SFW-Gated Opt-In Mature Subsystem (`PROP-GATE-SFW-01`, `PROP-VAULT-ENC-01`, `PROP-SINK-MATURE-01`, `PROP-PORTAL-WS-01`)**: `maelstrom-core` stays 100% SFW and boots into `sfw_strict`; mature workspaces require `LocalOnly` egress lock, `ephemeral_ram = true`, AES-256 `vault.db` (`sqlcipher`), unified `F12` Boss-Key teardown, and read-only `mature-sinks` Cargo-feature consumers (`buttplug`/`TCode v0.4` haptics, `LocalOnly` abliterated SLM translator overlay, LAN loupe, companion) with zero `GameInputLease` access.
- **Long-Horizon Foundry Capstone (`PROP-FOUNDRY-01`)**: Compile distilled cross-game mechanics into standalone Bevy ECS vertical slices with `bevy_remote` (BRP) so Maelstrom can playtest and patch its own generated prototypes.
