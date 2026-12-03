# Maelstrom Roadmap

Maelstrom is a lightweight, game-neutral Windows desktop game-player and experiment workbench built around a **pure-Rust canonical runtime** (`crates/maelstrom-*` + `MaelstromNavigation`). Game-specific knowledge, build specs, UI bindings, and optional sidecar logic live in portable `.mpck` cartridges and `games/<slug>/` packs rather than hardcoded inside the engine.

Ordering below reflects **dependency and offline-vs-live readiness**, not calendar dates. Treat [PROPOSED_CHANGES.md](coordination/PROPOSED_CHANGES.md) as the agent-owned technical decision ledger (dependencies, schemas, duplication watch), [workstreams.json](coordination/workstreams.json) and [claims.json](coordination/claims.json) as file/task ownership, and **this document as the active execution plan**.

---

## 1. Current Baseline (`maelstrom/rust-architecture-v1`)

| Layer | Status | Verified Offline Baseline |
| --- | --- | --- |
| **Pure-Rust Runtime** | Active canonical target | 9 workspace crates (incl. `xtask`, `285+` `.rs` files across `crates/` + `MaelstromNavigation`), `0` `unwrap_expect` and `0` `undocumented_unsafe` (`python tools/check_glassbox.py --strict`). |
| **Host & Control Plane** | Offline E2E complete | `RustJobDeckHost` (`120` named-pipe commands, per its `capabilities` list on 2026-12-02), native `rmcp` `MaelstromMcpServer` (`60` privilege-gated tools, per `mcp_host` tests), `StudioShellState` (`crates/maelstrom-ide` with Pack Workshop / BuildSpec / Episode Timeline), `Win32TrayIcon`, `rust_installer.rs`, `maelstrom-runner --scorecard`, `cargo xtask check`. |
| **Game-Neutral Engine Isolation** | Verified default (`default = []`) | `UniversalGoal` / 12-verb `CapabilityVerb` / `BuildSpec` / `WorkspacePortfolioScheduler` (`maelstrom-core`), `maelstrom-ide` has zero `maelstrom-w101` dependency, `maelstrom-platform` defaults to `default = []` (`w101-builtin` is strictly opt-in; gated in CI + `tools/local_gate.py`). |
| **Game Packs & WASM Sidecars** | 3 real games packaged | `games/w101`, `games/minecraft`, and `games/dodge` each ship `manifest.json`, `decks.json`, `build-specs.json`, `intents.json`, and `.wat` WASM sidecars verified via `--mpck pack`/`verify`, cross-game WASM parity tests, and a `1,080`-tick multi-game fault-injection DST (Dodge closed loop against a calibrated world model; W101 and Minecraft still open loop, see O2.1). `games/w101` also exports `combat_knowledge.json`, `world_topology.json`, and `quest_anchors.json`. |
| **Legacy C# & Python Surfaces** | **Stage R0 — Frozen & Deprecated** | `ProjectMaelstrom/` (WinForms, `JobDeckHost.cs`, `MaelstromRustBridge.cs`), `Installer/`, and `tools/maelstrom_mcp_server.py` are feature-frozen (`tools/skeleton_autofill.py` was removed 2026-12-02 after a recorded parity check) per [LEGACY_SURFACE_RETIREMENT_PLAN.md](LEGACY_SURFACE_RETIREMENT_PLAN.md). No new features are added there; only test/bug fixes until Live Stages R1–R3 retire them. |

*Source exists, offline test passed, installed, and live-qualified remain strictly distinct facts.*

---

## 2. Active Offline Execution Plan (Work to Execute Until Live Is Available)

Everything in Phases **O1–O5** is 100% offline, verifiable through `python tools/local_gate.py --head --full` and `python tools/check_glassbox.py --strict`, and requires zero live game window or desktop actuation.

### Phase O1 — Multi-Game Pack Parity & Draining `maelstrom-w101` Out of Rust Core
*Goal: Make the pure game-neutral host (`--no-default-features`) capable of driving W101, Minecraft, and Dodge entirely from `.mpck` cartridges + WASM sidecars without compiling legacy game crates.*

| Order | Work Package | Concrete Deliverables | Offline Acceptance Gate |
| --- | --- | --- | --- |
| **O1.1** | **Complete `BuildSpec` & `intents.json` for Minecraft and Dodge** | Add `games/minecraft/{build-specs.json, intents.json}` (e.g. redstone/farm build phases + intent mappings) and `games/dodge/{build-specs.json, intents.json}` (bounded survival/lane policies), matching `games/w101/`. | `--mpck pack` + `--mpck verify` + `verify_schema` pass strict capability-binding checks for all 3 games under `--no-default-features`. |
| **O1.2** | **Externalize remaining static W101 data tables** | Move remaining hardcoded lookup tables out of `crates/maelstrom-w101` (`w101_game_pack.rs`, `fishing_domain.rs`, `pet_pavilion_orchestrator.rs`, `quest_domain.rs`, `silver_chest_orchestrator.rs`) into SHA-256-pinned JSON blocks under `games/w101/` loaded via `load_workspace_knowledge_dir`. | Exact round-trip parity tests between externalized JSON packs and legacy Rust constants; `.mpck` digest pinning rejects 1-byte tampering. |
| **O1.3** | **Real compiled `.wasm` decision sidecars** | Compile pure-logic W101/Minecraft/Dodge decision kernels (e.g., Pet Dance / Conjuration / Silver Chest / Combat turn scorer / Minecraft build planner / Dodge lane dodger) to sandboxed `.wasm` sidecars honoring `WasmAdapterHost::invoke_capability_bytes` (`64 KiB` memory/ABI cap, zero host ambient access). | `mpck-invoke-wasm` / `mpck_invoke_wasm` E2E tests prove identical decisions between `.wasm` sidecars and reference Rust logic under `StoreLimitsBuilder` memory/fuel limits. |
| **O1.4** | **Flip `maelstrom-platform` default to pure game-neutral** | Change `crates/maelstrom-platform/Cargo.toml` from `default = ["w101-builtin"]` to `default = []`, keeping `w101-builtin` strictly opt-in until `crates/maelstrom-w101` and `crates/maelstrom-fallback` are archived/deleted. | Default `cargo test --workspace` runs `maelstrom-platform` game-neutrally; `--features w101-builtin` continues passing in CI during transition. |

### Phase O2 — Closed-Loop Digital-Twin Simulation, Perception & Pure-Rust Scorecard
*Goal: Stress-test the entire decision/execution/safety stack against realistic multi-tick mock games and perturbed synthetic frames offline.*

| Order | Work Package | Concrete Deliverables | Offline Acceptance Gate |
| --- | --- | --- | --- |
| **O2.1** | **Closed-loop multi-tick mock game simulators (DST)** | Extend `crates/maelstrom-platform/src/soak_harness.rs` with deterministic mock worlds (W101 Pet Dance/Garden/Combat state machine, Minecraft Redstone `BuildSpec` state machine, Dodge 2D lane simulator) wired through `UniversalGoal -> WorkspacePortfolioScheduler -> .mpck -> WASM -> LeafExecutor -> ReplayIndexStore` with fault injection (stale frames, focus loss, loading screens, identity mismatch, dropped clicks). | Deterministic seeded soak tests pass zero-panic, zero-stuck-key, and verified fail-closed safety assertions across 1,000+ simulated ticks per game. Status 2026-12-02: partial. `run_closed_loop_multi_game_dst` runs 360 ticks per game with veto, identity and stale-frame faults; the scheduler rejects every vetoed and unverified tick. Dodge runs closed loop in `dodge_world.rs` (rules checked against 200 recorded deaths: mob motion within 0.002 px, hit row exact in 140/200). Loading screens (through the scheduler veto) and dropped clicks are injected too. W101/Minecraft mock worlds and the `.mpck`/`LeafExecutor` step are still open. |
| **O2.2** | **Pure-Rust ROI perception & synthetic perturbation suite** | Integrate `imageproc` (4-vector candidate in `PROPOSED_CHANGES.md` §F.11, `control` ring only) into `adapter_sensors.rs` / `maelstrom-reflex` for pure-Rust ROI normalization, morphology, and thresholding; add synthetic PNG fixtures covering `minecraft-gui` scaling, DPI/HDR `FP16->BGRA8` tonemapping, lighting shifts, and low-texture optical-flow stagnation (`StuckHighTexture` vs `LowTextureUncertain`). | Synthetic perturbation tests pass across all declared scales without regressions in `DeltaVisionGater` or `HysteresisMonitor`. |
| **O2.3** | **First-class pure-Rust `maelstrom-runner --scorecard` CLI** | Wire `crates/maelstrom-core/src/replay_scorecard.rs` into `runner_main.rs` (`--scorecard`) with `--ablate`, `--compare-baseline` Ghost A/B diff, SPC >3σ drift warnings, and `AuditChain` verification matching `tools/replay_scorecard.py`. | Byte/field parity test on `tools/fixtures/replay_scorecard_baseline.json` matches Python scorecard; CI runs the Rust scorecard directly. |

### Phase O3 — Pure-Rust Studio Workbench & Offline Authoring UI (`crates/maelstrom-ide`)
*Goal: Close the authoring gaps noted in [PRODUCT.md](PRODUCT.md) so users can inspect packs, edit routines, dry-run simulations, and review replay evidence visually without editing JSON.*

| Order | Work Package | Concrete Deliverables | Offline Acceptance Gate |
| --- | --- | --- | --- |
| **O3.1** | **Pack Workshop pane** | Wire visual `.mpck` inspect, diff, sidecar preflight status, WASM capability dry-run tester, and `CandidatePatchSet` review/admission controls in `crates/maelstrom-ide/src/studio_shell.rs` over `RustJobDeckHost` named pipes. | Offline Studio state & named-pipe E2E tests cover load → verify → inspect routines → invoke WASM → admit/reject overlay hunk. |
| **O3.2** | **Routine Deck, `BuildSpec` & Portfolio visualizer** | Add visual `BuildSpec` phase DAG view, `UniversalGoal` / `WorkspacePortfolioScheduler` utility breakdown inspector, and interactive card/rung dry-run editor (`LadderLogicInspector` + `DeckCard` properties). | Unit + pipe-roundtrip tests prove edited cards/specs validate, reject unknown capabilities/facts fail-closed, and round-trip cleanly without raw JSON edits. |
| **O3.3** | **Episode Timeline & Ghost A/B Replay Explorer** | Wire `ReplayIndexStore` (`EvidenceChain` `5W1H + BDA` queries) and Episode Timeline Exporter into Studio's `InputRoll` / viewport panes so recorded or simulated runs can be scrubbed and diffed baseline-vs-candidate offline. | Offline fixture replay renders timeline events, `EvidenceChain` drill-down, and Ghost A/B divergence markers cleanly. |
| **O3.4** | **Studio `egui` / `egui_tiles` refresh** | Upgrade `egui` / `egui_tiles` once O3.1–O3.3 panel layouts stabilize (tracked in `PROPOSED_CHANGES.md` §F.11). | Clean release build, zero warnings, all `maelstrom-ide` tests pass. |

### Phase O4 — Pure-Rust Engineering Toolchain (`cargo xtask` & Automated Assurance)
*Goal: Move repo verification and developer tooling onto pure Rust as well (`PROP-RUST-ECOSYSTEM-01`), keeping `tools/local_gate.py` working until full cutover.*

| Order | Work Package | Concrete Deliverables | Offline Acceptance Gate |
| --- | --- | --- | --- |
| **O4.1** | **`cargo xtask` governance & parity checks** | Introduce an offline workspace `xtask` crate porting `check_glassbox.py`, `check_ffi_abi.py`, `adapter_manifest.py`, and `check_project_board.py` to pure Rust (`clap`/`toml`), verified head-to-head against the existing Python scripts. | `cargo xtask check` matches Python gate outputs identically on both clean and injected-failure fixtures. |
| **O4.2** | **CI formal & supply-chain hardening** | Wire `cargo-deny` (`deny.toml` already committed), property/fuzz smoke suites, and bounded `#[cfg(kani)]` verification jobs into `.github/workflows/ci.yml`. | CI workflows run cleanly on every push/PR with zero skipped security/GlassBox checks. |

### Phase O5 — Advisory Offline ML / Organelle Foundations *(Low Priority — Only After O1–O4)*
*Goal: Prepare strictly advisory, zero-Python local perception/policy experiments on recorded offline corpora without ever granting learned models executive authority.*

- Evaluate `candle-core` / `ort` (`load-dynamic`) on recorded offline traces for messy HUD/UI classification or compact action-chunking students (`PROP-ORGANELLE-01`), strictly publishing `Candidate` facts scored by `replay_scorecard` and gated by `ObservedVerified` postconditions.

---

## 3. Live-Gated Milestones & Legacy Surface Retirement *(Held Until Live Is Available)*

No shipped legacy surface is deleted before its Rust replacement passes its corresponding live gate (see [LEGACY_SURFACE_RETIREMENT_PLAN.md](LEGACY_SURFACE_RETIREMENT_PLAN.md) and [BUNDLE_3D1_OBSERVE_RUNBOOK.md](BUNDLE_3D1_OBSERVE_RUNBOOK.md)):

| Stage | Prerequisite Live Gate | Retirement / Product Outcome |
| --- | --- | --- |
| **Stage R1 — Retire Python Runtime Workers** | `Bundle 3D-1` Live `Observe` smoke check (`maelstrom-runner --serve-mcp`, `adapter-pin-fingerprint`, `preflight-window`, WGC + WASAPI, `shadow-record`) against Minecraft or Wizard101. | Switch MCP configs to `maelstrom-runner --serve-mcp`; remove `tools/maelstrom_mcp_server.py` (`tools/skeleton_autofill.py` already removed 2026-12-02). |
| **Stage R2 — Retire C# Installer (`MaelstromSetup.exe`)** | `Bundle 3D-2` Live bounded `Play` qualification on Minecraft (`Sprint`/`Sneak`, `CursorLockGuard`, verified cleanup) and W101 (Gap 4 `ScopedHookTransaction`, Pet Dance / Fairgrounds under [W101_CLIENT_SIDE_EXCEPTION_20261110.md](W101_CLIENT_SIDE_EXCEPTION_20261110.md)), plus 1 clean install/uninstall cycle via `scripts/build_desktop_rust.ps1`. | Promote `scripts/build_desktop_rust.ps1` in `PACKAGING.md`; remove `Installer/`, `Installer.Tests/`, `scripts/build_installer.ps1`, and CI installer job. |
| **Stage R3 — Final Single-Rust-Host Cutover** | Stage R2 + 1 full operator cycle run end-to-end from Rust Studio (`crates/maelstrom-ide`) + `Win32TrayIcon` with zero WinForms fallback. | Remove `MaelstromHomeForm.cs`, `MaelstromTrayHost.cs`, `JobDeckHost.cs`, `MaelstromCli.cs`, `GameAdapterSkeleton.cs`, `GameAdapterRegistry.cs`, and `MaelstromRustBridge.cs`; remove `dotnet` gate from `tools/local_gate.py`; slim or retire `crates/maelstrom-ffi`. |

### Live Gameplay Qualification Curriculum *(Post-Cutover / Authorized Live Sessions Only)*
1. **Complete Pet Dance Visit (W101):** approach/sigil → arena → Play/loading → specialist → results → no-feed exit → verified native Idle across repeat visits.
2. **Spatial & Board Skills:** W101 Home Navigation, Potion Motion, Conjuration perception, Dodge continuous movement/survival, and Minecraft bounded starter routines (`BuildSpec` phases).
3. **Teaching & Authoring Loop:** long-session recording → `skeleton_autofill` `CandidatePatchSet` → Studio review/admission → fresh-session replay verification.
4. **Composed Multi-Activity & Multi-Wizard Portfolio Loops:** generic Quest/Combat loop (verified card identity, geometry, selection, before/after objective progress) and identity-verified wizard switching (`ExactIdentityRef` separated from advisory `SoftProfile`, separate energy/snack/spending policies, zero timer manipulation or Crown Shop purchases).

---

## 4. Non-Negotiable Runtime & Evidence Boundaries

- **Single Input Owner & Safety Floor:** One `GameInputLease` / scheduler owns actuation; `Observe` vs `Play` permission is strictly orthogonal to `SAFE` vs `NORMAL` resume policy; explicit pause/stop and hard-stop keypresses always win; Crown Shop purchases and volume changes remain excluded; unattended runs never feed snacks.
- **UI-Only Default & W101 Exception:** General games stay UI-only. The [W101 client-side exception](W101_CLIENT_SIDE_EXCEPTION_20261110.md) authorizes reviewed read-only memory/hook integration under the single scheduler; network manipulation remains excluded and installed game files stay read-only.
- **No Unstamped / Ungated Commits:** Every change passes `python tools/local_gate.py` (pre-commit hook + `--head --full` before handoff) and `python tools/check_glassbox.py --strict`.
- **Historical Context:** Earlier November C# checkpoints and navigation logs are preserved in [navigation checkpoints archive](history/NAVIGATION_CHECKPOINTS_202611.md), [RUST-LIVE-RELEASE-62.md](coordination/results/RUST-LIVE-RELEASE-62.md), and [INDEX.md](INDEX.md).
