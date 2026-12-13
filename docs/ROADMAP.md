# Maelstrom Roadmap

Maelstrom is a lightweight, game-neutral Windows desktop game-player and experiment workbench built around a **pure-Rust canonical runtime** (`crates/maelstrom-*` + `MaelstromNavigation`). Game-specific knowledge, build specs, UI bindings, and optional sidecar logic live in portable `.mpck` cartridges and `games/<slug>/` packs rather than hardcoded inside the engine.

Ordering below reflects **dependency and offline-vs-live readiness**, not calendar dates. Treat [PROPOSED_CHANGES.md](coordination/PROPOSED_CHANGES.md) as the agent-owned technical decision ledger (dependencies, schemas, duplication watch), [workstreams.json](coordination/workstreams.json) and [claims.json](coordination/claims.json) as file/task ownership, and **this document as the active execution plan**.

---

## 1. Current Baseline (`maelstrom/rust-architecture-v1`)

| Layer | Status | Verified Offline Baseline |
| --- | --- | --- |
| **Pure-Rust Runtime** | Active canonical target | 8 workspace crates (`maelstrom-core`, `maelstrom-platform`, `maelstrom-reflex`, `maelstrom-ide`, `maelstrom-navigation`, `maelstrom-w101`, `maelstrom-fallback`, `xtask`; `maelstrom-ffi` retired `f895bfdf`), `0` `unwrap_expect`, `0` `undocumented_unsafe`, and `0` `missing_module_header` (`cargo xtask verify-glassbox` + `verify-docs`). |
| **Maelstrom + Marionette Seam** | Offline E2E complete | Self-declarative `MasterRegistry` / `ModuleRegistry` (`maelstrom-core`), `LogicalKey` / `Observation` / `Command` / `LogicalBlackboard` (`logical_contract.rs`), soft-coded read-only `MemoryPlaneProfile` (`memory_plane.rs`), single-owner `HostAttachmentLifecycle` (`attachment_lifecycle.rs`), and 16-verb `marionette.rs` matrix (`0` open gaps across W101 and Minecraft; `Observe` vs `Play` gated on `platform.input.os-lease`). |
| **Host, MCP & Studio** | Offline E2E complete | `RustJobDeckHost` (`deck_pipe_server.rs`, dual `scheduler.lock` + `operations/scheduler.lock` interlock, `"shadow-ecs-tick"`, persistent multi-request duplex pipe sessions, shared per-user `UserInputLease`), `ResidentDataPlane` (`resident_data_plane.rs` 5-verb catalog/get/sample/subscribe/since + lock-free WAL query), native `rmcp` `MaelstromMcpServer` (`91` privilege-gated tools: `57` `Observe`, `33` `Propose`, `1` `Actuate`), `StudioShellState` (`crates/maelstrom-ide` with Pack Workshop, Draft Evaluator, Diego Observer, Shadow-ECS & Span Scrubber Inspector, BuildSpec Phase DAG & DeckCard Editor, and Episode Timeline), and pure-Rust `.cmd` launchers. |
| **Game-Neutral Engine Isolation** | Verified default (`default = []`) | `UniversalGoal` / 12-verb `CapabilityVerb` / `BuildSpec` / `WorkspacePortfolioScheduler` (`maelstrom-core`), `maelstrom-ide` has zero `maelstrom-w101` dependency, and `maelstrom-platform` defaults to `default = []` (`w101-builtin` is opt-in; gated in CI + `cargo xtask gate`). |
| **Game Packs & WASM Sidecars** | 3 real games packaged | `games/w101`, `games/minecraft`, and `games/dodge` ship `manifest.json`, `decks.json`, `build-specs.json`, `intents.json`, and `.wat` WASM sidecars verified via `--mpck pack`/`verify`; `games/w101` also ships `memory-bindings.json`, `combat_knowledge.json`, `world_topology.json`, and `quest_anchors.json`. |
| **Legacy C#, FFI, Node-RED & Python Surfaces** | **C# / FFI / Node-RED Retired; Python Draining** | C# (`ProjectMaelstrom/`, `Installer/`, `DevTools/*`) was retired 2026-12-05 (`ad62e004`, [CSHARP_RETIREMENT_20261205.md](CSHARP_RETIREMENT_20261205.md)), `integrations/node-red` retired (`6cf04b8e`), `crates/maelstrom-ffi` retired (`f895bfdf`), and `tools/maelstrom_mcp_server.py` + `tools/diego_observer.py` + 30+ standalone Python CLIs retired ([LEGACY_SURFACE_RETIREMENT_PLAN.md](LEGACY_SURFACE_RETIREMENT_PLAN.md)). Remaining `tools/*.py` scripts are offline research/fixture utilities being drained to Rust with zero new Python/C# permitted. |

*Source exists, offline test passed, installed, and live-qualified remain strictly distinct facts.*

---

## 2. Active Offline Execution Plan (Work to Execute Until Live Is Available)

Everything in Phases **O1–O5** is 100% offline, verifiable through `cargo xtask gate --head --full` and `cargo xtask verify-glassbox`, and requires zero live game window or desktop actuation.

### Phase O1 — Multi-Game Pack Parity & Draining `maelstrom-w101` Out of Rust Core
*Goal: Make the pure game-neutral host (`--no-default-features`) capable of driving W101, Minecraft, and Dodge entirely from `.mpck` cartridges + WASM sidecars without compiling legacy game crates.*

| Order | Work Package | Concrete Deliverables | Offline Acceptance Gate |
| --- | --- | --- | --- |
| **O1.1** | **Complete `BuildSpec` & `intents.json` for Minecraft and Dodge** | **Done (`games/minecraft/{build-specs.json, intents.json}` & `games/dodge/{build-specs.json, intents.json}`).** | `--mpck pack` + `--mpck verify` + `verify_packs` pass strict capability-binding checks for all 3 games under `--no-default-features`. |
| **O1.2** | **Externalize remaining static W101 data tables** | **Done (`games/w101/{pack-tables.json, combat_knowledge.json, world_topology.json, quest_anchors.json, activity_catalog.json, fishing_catalog.json, pet_and_chest_catalog.json, gardening_and_bazaar_catalog.json, pet_talents.json}`).** | Exact round-trip parity & provenance tests (`mpck_tools.rs`, `catalog_provenance_tests.rs`, `pet_talent_calculator.rs`) pass; `.mpck` SHA-256 digest pinning rejects 1-byte tampering. |
| **O1.3** | **Real compiled `.wasm` decision sidecars** | **Done (`games/w101/sidecars/*.wat`, `games/minecraft/sidecars/mc_redstone_adapter.wat`, `games/dodge/sidecars/dodge_lane_adapter.wat`).** | `mpck-invoke-wasm` / `mpck_invoke_wasm` E2E tests prove deterministic decisions under `StoreLimitsBuilder` memory/fuel limits. |
| **O1.4** | **Flip `maelstrom-platform` default to pure game-neutral** | **Done (`crates/maelstrom-platform/Cargo.toml` sets `default = []`).** Keep `w101-builtin` strictly opt-in while draining remaining hardcoded W101 logic into pack data + sidecars. | Default `cargo test --workspace` runs `maelstrom-platform` game-neutrally; `--features w101-builtin` continues passing in CI. |

### Phase O2 — Closed-Loop Digital-Twin Simulation, Perception & Pure-Rust Scorecard
*Goal: Stress-test the entire decision/execution/safety stack against realistic multi-tick mock games and perturbed synthetic frames offline.*

| Order | Work Package | Concrete Deliverables | Offline Acceptance Gate |
| --- | --- | --- | --- |
| **O2.1** | **Closed-loop multi-tick mock game simulators (DST)** | Extend `crates/maelstrom-platform/src/soak_harness.rs` with deterministic mock worlds (W101 Pet Dance/Garden/Combat state machine, Minecraft Redstone `BuildSpec` state machine, Dodge 2D lane simulator) wired through `UniversalGoal -> WorkspacePortfolioScheduler -> .mpck -> WASM -> LeafExecutor -> ReplayIndexStore` with fault injection (stale frames, focus loss, loading screens, identity mismatch, dropped clicks). | Deterministic seeded soak tests pass zero-panic, zero-stuck-key, and verified fail-closed safety assertions across 1,000+ simulated ticks per game. Status 2026-12-06: `run_closed_loop_multi_game_dst` (360 ticks/game) + `closed_loop_shadow_ecs_multi_game_dst_enforces_fail_closed_invariants` (120 Shadow-ECS ticks/game across W101, Minecraft, Dodge with `Loading`, `NeedsRecheck`, and `keep_out` fault injection) pass offline; `dodge_world.rs` runs closed loop against 200 recorded deaths. |
| **O2.2** | **Pure-Rust ROI perception & synthetic perturbation suite** | **Done offline (`crates/maelstrom-reflex/src/roi_perturbation.rs`, zero extra deps).** Pure-Rust ROI contrast normalization, Otsu thresholding, `3×3` binary erosion/dilation/opening/closing morphology, `1x..4x` `minecraft-gui` bilinear resampling, `FP16->BGRA8` Reinhard/sRGB HDR tonemapping, and `StuckHighTexture` vs `LowTextureUncertain` optical-flow separation. | `run_synthetic_perturbation_suite` passes (`min_mask_iou >= 0.85`, `max_hdr_tonemap_channel_delta <= 2`, exact `FlowMotionClass` separation). |
| **O2.3** | **First-class pure-Rust `maelstrom-runner --scorecard` CLI** | **Done.** `crates/maelstrom-core/src/replay_scorecard.rs` is wired into `runner_main.rs` (`--scorecard`) and `cargo xtask scorecard` / `cargo xtask check`; `.github/workflows/ci.yml` runs the Rust scorecard directly (`25b0a0cf`). | Baseline parity test on `tools/fixtures/replay_scorecard_baseline.json` passes; CI runs the Rust scorecard directly. |

### Phase O3 — Pure-Rust Studio Workbench & Offline Authoring UI (`crates/maelstrom-ide`)
*Goal: Close the authoring gaps noted in [PRODUCT.md](PRODUCT.md) so users can inspect packs, edit routines, dry-run simulations, and review replay evidence visually without editing JSON.*

| Order | Work Package | Concrete Deliverables | Offline Acceptance Gate |
| --- | --- | --- | --- |
| **O3.1** | **Pack Workshop pane** | **Done (`PackWorkshopState` in `crates/maelstrom-ide/src/studio_shell.rs`).** Visual `.mpck` inspect, diff, sidecar preflight status, WASM capability dry-run tester, and `CandidatePatchSet` review/admission controls over `RustJobDeckHost` named pipes. | Offline Studio state & named-pipe E2E tests cover load → verify → inspect routines → invoke WASM → admit/reject overlay hunk. |
| **O3.2** | **Routine Deck, `BuildSpec` & Portfolio visualizer** | **Done offline (`crates/maelstrom-ide/src/studio_shell.rs` + `ladder_logic_inspector.rs`).** Visual `BuildSpec` phase + failure-recovery DAG (`compute_build_spec_phase_dag`), `WorkspacePortfolioScheduler` utility preview, `LadderLogicInspector` blocked-contact diagnostics, and interactive fail-closed `DeckCard` (`decks.json`) & `BuildSpec` editors. | Unit + round-trip + headless `egui` tests prove edited cards/specs validate, reject unknown/keep-out/cyclic entries fail-closed, and round-trip without raw JSON edits. |
| **O3.3** | **Episode Timeline & Ghost A/B Replay Explorer** | **Done (`EpisodeTimelineState` & `ShadowEcsInspectorState` Action-Span Scrubber in `crates/maelstrom-ide/src/studio_shell.rs`).** | Offline fixture & named-pipe replay renders timeline events, `EvidenceChain` drill-down, Action-Span Scrubber, and Ghost A/B divergence markers cleanly. |
| **O3.4** | **Studio `egui` / `egui_tiles` refresh** | Upgrade `egui` / `egui_tiles` once O3.1–O3.3 panel layouts stabilize (tracked in `PROPOSED_CHANGES.md` §F.11). | Clean release build, zero warnings, all `maelstrom-ide` tests pass. |

### Phase O4 — Pure-Rust Engineering Toolchain (`cargo xtask` & Automated Assurance)
*Goal: Move repo verification and developer tooling onto pure Rust as well (`PROP-RUST-ECOSYSTEM-01`), with the commit gate and its checks already Rust (`cargo xtask gate`).*

| Order | Work Package | Concrete Deliverables | Offline Acceptance Gate |
| --- | --- | --- | --- |
| **O4.1** | **`cargo xtask` governance & parity checks** | **Done (`crates/xtask` 12-gate suite + `cargo xtask gate` + `dev-schedule-review`, with `check_project_board.py`, `adapter_manifest.py`, `post_patch_gate.py`, and 45+ superseded Python CLIs/tests retired in `crates/xtask/retired_paths.txt`).** | `cargo xtask check` passes all 12 checks (`board`, `claims`, `glassbox`, `docs`, `packs`, `pack-references`, `capabilities`, `integration-map`, `scorecard`, `encoding`, `response`). |
| **O4.2** | **CI formal & supply-chain hardening** | **Done (`cargo-deny` in `.github/workflows/ci.yml` + `deny.toml`, `#[cfg(kani)]` harnesses in `maelstrom-core`, 1,792-trial seeded property-fuzz suite in `crates/maelstrom-core/tests/kernel_property_invariants.rs`, and `cargo xtask dev-schedule-review` in `crates/xtask/src/devops_queue.rs`).** | CI workflows run `cargo xtask gate --audit`, `cargo test --workspace --locked`, `cargo xtask check`, `w101-builtin`, and `cargo deny check`. |

### Phase O5 — Advisory Offline ML / Organelle Foundations *(Low Priority — Only After O1–O4)*
*Goal: Prepare strictly advisory, zero-Python local perception/policy experiments on recorded offline corpora without ever granting learned models executive authority.*

- Evaluate `candle-core` / `ort` (`load-dynamic`) on recorded offline traces for messy HUD/UI classification or compact action-chunking students (`PROP-ORGANELLE-01`), strictly publishing `Candidate` facts scored by `replay_scorecard` and gated by `ObservedVerified` postconditions.

---

## 3. Cutover Record & Live Qualification Gates

Source removal of the C# WinForms application, C# `JobDeckHost`, C# installer (`ad62e004`), `integrations/node-red` (`6cf04b8e`), `crates/maelstrom-ffi` (`f895bfdf`), and Python MCP/Diego/Workshop launchers (`b0764ecc`..`25b0a0cf`) was executed by owner direction on 2026-12-05 / 2026-12-06 (see [CSHARP_RETIREMENT_20261205.md](CSHARP_RETIREMENT_20261205.md) and [LEGACY_SURFACE_RETIREMENT_PLAN.md](LEGACY_SURFACE_RETIREMENT_PLAN.md)). **Removing legacy source does not qualify the Rust replacements in a live game.** Live admission remains governed by [PIPELINE.md](coordination/PIPELINE.md) and [BUNDLE_3D1_OBSERVE_RUNBOOK.md](BUNDLE_3D1_OBSERVE_RUNBOOK.md):

| Stage | Live Gate (`PIPELINE.md`) | Required Evidence Before Claiming Live Support |
| --- | --- | --- |
| **Live Gate L1 — `Observe` Vertical Slice** | `P-1` / `Bundle 3D-1` Live `Observe` check (`maelstrom-runner --qualify-pack --live-observe`, `preflight-window`, WGC + WinRT OCR + HUD sensors, `cleanup-verify`) against Wizard101 or Minecraft. | Recorded receipt in `LIVE_QUALIFICATION_RECORD.md` with verified PID/HWND, full 64-hex SHA-256 build pin, same-frame sensor validation, and clean OS state. **Status 2026-12-07:** Minecraft Bedrock `L1 Observe` + cross-desktop `--serve-pipe` telemetry verified (`MC-L1-OBSERVE-20261207`, `MC-L1-INWORLD-PIPE-20261207`); Wizard101 `L1 Observe`, live Marionette `memory-bindings.json` reads, and live `"shadow-ecs-tick"` soak remain **open**. |
| **Live Gate L2 — Bounded `Play` & Fault Interruption** | `P-34`–`P-36` / `P-38`–`P-39` bounded single-action `Play` under exclusive `UserInputLease`, foreground loss + exact-generation lease revocation release (`< timeout`), and fresh before/after observation. | Recorded receipt proving one bounded action, acknowledged key/button release, measurable post-dispatch state change, and verified OS key cleanup. **Status 2026-12-07:** **Open** (requires interactive `WinSta0\Default` foreground session + disposable Win32 fault targets for `P-38`/`P-39`). |
| **Live Gate L3 — End-to-End Studio & Installer Cycle** | Per-user Rust bundle staged/verified via `rust_installer.rs` / `scripts/build_desktop_rust.ps1` + operator session through `maelstrom-rust-preview` (`crates/maelstrom-ide`). | Clean install, observe/bounded-play receipt, and clean uninstall preserving user `data/`. **Status 2026-12-07:** Per-user `dist/maelstrom-rust` bundle stage/verify/clean-uninstall proven; interactive Studio + live `Play` receipt remain **open** on L2. |

### Live Gameplay Qualification Curriculum *(Post-Cutover / Authorized Live Sessions Only)*
1. **Complete Pet Dance Visit (W101):** approach/sigil → arena → Play/loading → specialist → results → no-feed exit → verified native Idle across repeat visits.
2. **Spatial & Board Skills:** W101 Home Navigation, Potion Motion, Conjuration perception, Dodge continuous movement/survival, and Minecraft bounded starter routines (`BuildSpec` phases).
3. **Teaching & Authoring Loop:** long-session recording → `skeleton_autofill` `CandidatePatchSet` → Studio review/admission → fresh-session replay verification.
4. **Composed Multi-Activity & Multi-Wizard Portfolio Loops:** generic Quest/Combat loop (verified card identity, geometry, selection, before/after objective progress) and identity-verified wizard switching (`ExactIdentityRef` separated from advisory `SoftProfile`, separate energy/snack/spending policies, zero timer manipulation or Crown Shop purchases).

---

## 4. Non-Negotiable Runtime & Evidence Boundaries

- **Single Input Owner & Safety Floor:** One `GameInputLease` / scheduler owns actuation; `Observe` vs `Play` permission is strictly orthogonal to `SAFE` vs `NORMAL` resume policy; explicit pause/stop and hard-stop keypresses always win; Crown Shop purchases and volume changes remain excluded; unattended runs never feed snacks.
- **UI-Only Default & W101 Exception:** General games stay UI-only. The [W101 client-side exception](W101_CLIENT_SIDE_EXCEPTION_20261110.md) authorizes reviewed read-only memory/hook integration under the single scheduler; network manipulation remains excluded and installed game files stay read-only.
- **No Unstamped / Ungated Commits:** Every change passes `cargo xtask gate` (pre-commit hook + `--head --full` before handoff) and `cargo xtask verify-glassbox`.
- **Historical Context:** Earlier November C# checkpoints and navigation logs are preserved in [navigation checkpoints archive](history/NAVIGATION_CHECKPOINTS_202611.md), [RUST-LIVE-RELEASE-62.md](coordination/results/RUST-LIVE-RELEASE-62.md), and [INDEX.md](INDEX.md).
