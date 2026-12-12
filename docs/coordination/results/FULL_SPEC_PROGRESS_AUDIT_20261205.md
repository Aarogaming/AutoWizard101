# Full spec audit and progress report — 2026-12-05

Status: **read-only audit**. No build, test suite, dependency add, install, capture, input, live session or game action was performed for this report. Tools used were `cargo xtask` and plain file reads. Claim: `CORE-FULL-SPEC-AUDIT-01`.

Scope: AutoWizard101 / Maelstrom on branch `maelstrom/rust-architecture-v1`. Sources: `docs/ROADMAP.md`, `docs/RUST_MIGRATION_PROGRESS.md`, `docs/coordination/PROPOSED_CHANGES.md`, `docs/CSHARP_RETIREMENT_20261205.md`, `docs/coordination/LIVE_QUALIFICATION_RECORD.md`, the result documents under `docs/coordination/results/`, the workstream/claim registry, and current Rust source paths.

## 1. Executive status

- **Rust is canonical.** The owner-directed C# cut-over is committed at `e8d2f35d`; the removal is documented in `docs/CSHARP_RETIREMENT_20261205.md`. 1,175 C# files were removed. This is a removal, not a completed behavioural port: `w101.travel`, `w101.autopilot`, `w101.interact` and `w101.fishing` are listed in `crates/xtask/pack_external_cards.txt` with no implementation.
- **Python is transitional.** Python remains for offline tooling and some tests; the owner's current direction is Rust-only for new code and tools.
- **The host/control plane is broad but under-qualified.** `RustJobDeckHost` advertises 124 named-pipe commands and the native MCP server 61 tools, but most live gates are still open.
- **Board is healthy; strict claim evidence is not.** `cargo xtask verify-board` passes. `cargo xtask verify-claims --strict` still reports other lanes' uncommitted owned paths; the normal commit gate treats those as expected in-progress work.
- **The dominant risk is vertical integration**, not missing libraries: many components are built and offline-tested, but few have end-to-end live receipts.

Status labels used below: **Offline-complete** (code + tests), **Fixture-qualified** (offline or disposable fixture receipts), **Live-qualified** (real target receipts), **Built-unqualified**, **Proposed**, **Blocked**, **Retired**.

## 2. Spec frontier matrix

| Frontier / spec | Current state | Evidence | Remaining gate |
|---|---|---|---|
| **Pure-Rust runtime and host** (`RustJobDeckHost`, `rmcp`, pipe framing, durable scheduler, lease, safety) | Offline-complete; fixture-qualified | 124 pipe commands, 61 MCP tools; `crates/maelstrom-platform/src/input_lease.rs`, `crates/maelstrom-core/src/dispatch_supervisor.rs`, `crates/maelstrom-core/src/durable_scheduler.rs`, `crates/maelstrom-core/src/operation_envelope.rs`; keyed-retry and crash-recovery receipts in `docs/coordination/LIVE_QUALIFICATION_RECORD.md` (P-17, torn-write, lost-reply, P-21) | Live W101 session soak; shipped callers retain stable keys across transport retries |
| **C# retirement / Rust cut-over** | Retired in source; behaviour partly unported | `e8d2f35d`, `docs/CSHARP_RETIREMENT_20261205.md`; C# removed from build/gate | Live install/uninstall cycle; restore or rewrite the four C#-only pack cards; verify packaged route with legacy runtime absent |
| **Python retirement** | Transitional | Python remains in `tools/` for offline analysis/tests; several Python checkers were replaced by `cargo xtask` commands | R1 live Observe smoke before switching MCP configs; retire remaining Python workers only after parity + live evidence |
| **Adapter skeleton, identity and onboarding** (`PROP-ADAPTER-01`, `PROP-ONBOARD-ATTACH-01`, `PROP-ATTACH-01`, `PROP-KEYMAP-01`, `PROP-WIN-EDGE-01`) | Offline-complete; fixture-qualified | `AdapterManifest`, `adapter-pin-fingerprint`, `preflight-window`, `AttachPacket`, `onboard-start/status/stop`; STALE-PIN-RETEST PASS, ONBOARD-ATTACH-E014 PASS, P-13 PASS | Access-denied sampling on a live window; `onboard-start` consumer separate qualification; pin installed Minecraft fingerprint (manifest still `auto`) |
| **Game packs and `.mpck`/WASM** (`PROP-PLUGIN-WASM-01`, O1) | Offline-complete for 3 games; fixture-qualified | `games/w101`, `games/minecraft`, `games/dodge` with manifest/decks/build-specs/intents/.wat; `--mpck pack/verify`; cross-game WASM parity; `cargo xtask verify-packs` PASS (3 packs) | Real compiled `.wasm` decision sidecars (O1.3); 1,000-tick closed-loop DST with `.mpck`/`LeafExecutor`; live cartridge-driven session |
| **Game-neutral engine IR** (`PROP-UNIVERSAL-GOAL-01`) | Offline-complete | `UniversalGoal`, 12-verb `CapabilityVerb`, `BuildSpec`, `WorkspacePortfolioScheduler` in `crates/maelstrom-core/src/universal_goal.rs`; `default = []` isolation | Multi-workspace live portfolio execution and identity separation |
| **Capture, OCR, sensors, calibration** (`PROP-FACTS-01`, `PROP-SENSOR-DEFAULT-01`, `PROP-HYSTERESIS-01`, O2.2) | Built-unqualified; partly failing | `crates/maelstrom-platform/src/wgc_capture.rs`, `crates/maelstrom-platform/src/winrt_ocr.rs`, `crates/maelstrom-platform/src/wasapi_loopback.rs`, `crates/maelstrom-platform/src/adapter_sensors.rs`, `FoveatedSensorSupervisor`; `P1-REV3-GLOBES` FAIL, `P1-FIRST-FRAME-RETEST` FAIL, `RUST-OCR-SUBSCRIBER-QUAL-01` FAIL; `HUD-calib` and `calib` files exist | D1 Observe host: exact-frame crops, orb-centre detection, `Unknown` on absent HUD, push subscriptions, live WGC/WASAPI soak |
| **Scheduler/safety/actuation** (`PROP-PLC-01`, `PROP-WATCHDOG-01`, `PROP-ACTUATION-01`, `PROP-LOOK-01`) | Offline-complete; fixture-qualified | byte-0 lease, hard-stop guard, scan-code backend, relative look, `CardScanSupervisor`, windowed watchdog/ACH; `DOD-01..03` PASS on headless Godot | Live pointer-lock soak, continuous Play loop, takeover/focus/loading interruption receipts, installed-release parity |
| **W101 client-side reads and patch resilience** (`PROP-W101-BUILD-REALIGN-01`, W101 exception) | Built-unqualified | `crates/maelstrom-platform/src/client_preflight.rs`, `crates/maelstrom-platform/src/client_memory.rs`, `crates/maelstrom-platform/src/scoped_hook.rs`, `crates/maelstrom-w101/src/memory_decoders.rs`, `crates/maelstrom-core/src/hypothesis_ledger.rs`; passive feed found no KI frame marker; S1 build detector still absent | D4 paired live observation; hook install/restore under owner scope; S1 tiered build detection and drift ledger |
| **Quest / fetch-quest loop** (`PROP-W101-FETCH-QUEST-LOOP-01`, recorded journal receipts) | Offline-complete for synthetic traces; live blocked | Seven-tick quest planner replay, WASM combat guard fixed, stage-ID and clock arbitration PASS in `docs/coordination/LIVE_QUALIFICATION_RECORD.md` | Real journal producer with stable IDs; Observe then one bounded Play cycle; no repeated `Space` on reward screen |
| **Minecraft back-end and achievements** (`PROP-MC-ACHIEVEMENT-OPERATIONS-01`, `CORE-MC-BACKEND-ADAPTER-01`) | Offline-complete; proposal | `cargo xtask minecraft-inspect`; games/minecraft/crafting.json, entities.json, blocks.json, farming.json, world_observations.json, pack-tables.json; save/config/datapack reads only | Pin Minecraft build; achievement-to-envelope compiler; held-out corpus; one owner-scoped bounded Play visit |
| **Replay, evidence and governance** (`PROP-REPLAY-IDX-01`, `PROP-SCORE-01`, `PROP-GOV-01`, `PROP-RUST-ECOSYSTEM-01`) | Offline-complete; fixture-qualified | `crates/maelstrom-platform/src/replay_index.rs`, `crates/maelstrom-core/src/decision_record.rs`, `crates/maelstrom-core/src/repro_bundle.rs`, `crates/maelstrom-platform/src/audit_chain.rs`, `--scorecard`, `cargo xtask gate`; `EXTERNAL-EFFECT-CRASH`, `STUDIO-KEYED-PIPE`, `RUST-BRIDGE-RESIDENT RETEST` PASS | Installed-release parity for post-stop writes; full 5W1H+BDA receipt from a live operation; strict claim evidence red on other lanes' uncommitted paths |
| **Studio, tray, installer, packaging** (O3, R2/R3) | Offline-complete; no installed operator cycle | `crates/maelstrom-ide` Pack Workshop/BuildSpec/Timeline, `StudioShellState`, tray types, `crates/maelstrom-platform/src/rust_installer.rs`, `scripts/build_desktop_rust.ps1` | One full Studio/tray operator cycle, clean install/uninstall, live pipe sync; four C#-only cards need Rust implementations |
| **Multiradix / HDC / advisory ML** (O5, Tier 4, `PROP-ORGANELLE-01`, `PROP-MEM-AUTO-01`) | Offline-complete; live-unqualified | `crates/maelstrom-core/src/multi_radix_frame.rs`, 64×64 Studio painter, `MaelstromMultiRadixSummary` FFI, Kani/property tests; `crates/maelstrom-core/src/ternary_hdc.rs`, `crates/maelstrom-core/src/intelligence_ladder.rs`, `crates/maelstrom-core/src/conformal_drift.rs` | D2 live chain: real frame → projection → RW proposal → FFI summary → Studio render → replay record; no actuation authority |
| **Training/tuning coverage** (audit `CORE-TRAINING-COVERAGE-AUDIT-01`) | Large gap | Dodge trainers/curricula and combat/card-image corpora exist; HUD ROIs, quest text/arrow, navigation/yaw, multiradix projection and audio cue lack dedicated corpus/tuner/holdout | Versioned corpora + tuners + holdouts with provenance and promotion through `crates/maelstrom-core/src/virtual_patch.rs` |
| **DevOps coordination and model handoffs** (`PROP-MODEL-HANDOFF-GATES-01`, `PROP-DEVOPS-ADVISORY-QUEUE-01`) | Proposed | Deterministic gates between model steps, advisory queue/capacity review, role lenses, attempt identity; registry/gates already Rust | Owner decides adoption; no authority change, external call or dependency in scope |

## 3. Progress by roadmap phase

- **O1 — Pack parity / extraction:** build-specs and intents exist for all three games; static W101 data partly externalized; real `.wasm` sidecars and the pure-neutral flip remain open. Status: **partial**.
- **O2 — DST / perception / scorecard:** 360 ticks/game with veto, identity and stale-frame faults; Dodge closed loop against 200 recorded deaths; W101/Minecraft mock worlds and `.mpck`/`LeafExecutor` step open; `imageproc` ROI work parked. Status: **partial**.
- **O3 — Studio workbench:** panels, pack validator, `.mpck` helpers, `InputRoll`, `LadderLogicInspector`, timeline state built; no installed full operator cycle. Status: **offline-complete, live-unqualified**.
- **O4 — Rust toolchain:** `cargo xtask gate`, `verify-board`, `verify-claims`, `verify-response`, `verify-glassbox`, `verify-packs`, `minecraft-inspect` landed; `cargo-deny` and supply-chain findings cleared except accepted advisories. Status: **complete for the local gate; CI formal verification still partial**.
- **O5 — Advisory ML:** zero-dep runtime slices landed; external crates/weights parked. Status: **proposed/low priority**.
- **R1–R3 retirement:** R1 (Python MCP) still gated on live Observe smoke; R2/R3 were written for a C# app that no longer exists, so only the Rust installer/packaging and operator-cycle portions remain meaningful. The tracker needs a spec update, not code deletion.

## 4. Live qualification programme

The deep-dive sequence from `docs/coordination/results/RUST-BUILT-UNQUALIFIED-INVENTORY-01.md` remains the organizing plan:

1. **D1 Observe host** — WGC first-frame, HUD sensor ROI, data-service push, independent witness. **Red.**
2. **D2 multiradix live chain** — real frame through projection, FFI summary, Studio render and replay. **Untested.**
3. **D3 scheduler/safety** — focus/loading/takeover, keyed retry, hard stop, stop-file shutdown. **Fixture PASS, installed release FAIL/parity pending.**
4. **D4 W101 client-side read path** — preflight, identity, read-only handle, scoped hook, paired witness. **Built, unqualified.**
5. **D5 cartridge-to-action** — `.mpck` verify, WASM invoke, leaf execute, evidence and scorecard. **Offline PASS, live untested.**
6. **D6 desktop lifecycle** — installed tray startup, long soak, disconnect/reattach, uninstall. **Untested.**
7. **D7 gameplay curriculum** — Pet Dance, spatial/board skills, teaching loop, multi-activity/multi-wizard. **Historical legacy receipts only; Rust path unqualified.**

Recent fixture receipts (keyed retry, onboard attach, audit recovery, resident bridge, studio keyed pipe, signal arena, quest stage attribution) prove deterministic behaviour in disposable harnesses, not game outcomes.

## 5. Top risks and spec drift

1. **Spec drift after C# removal.** `docs/ROADMAP.md` R1–R3 and `docs/RUST_MIGRATION_PROGRESS.md` still describe C#/Python dual-host retirement and python tools/local_gate.py. The active gate is `cargo xtask gate`.
2. **C#-only behaviour loss.** Four pack cards have no source after the cut-over; the spec must decide reimplementation or formal retirement.
3. **Built-unqualified breadth.** Most frontier rows are offline-complete but have no live receipts; benchmarking alone cannot close them.
4. **Training/tuning gap.** Dedicated corpora exist for Dodge and parts of combat/vision, but not for HUD ROIs, quest text/arrow, navigation, multiradix or audio cue latency.
5. **Registry hygiene.** Board is valid; strict claim evidence still fails on other lanes' uncommitted owned paths, and several result docs remain untracked.
6. **Patch resilience.** Each W101 executable rebuild can invalidate pins and offsets; S1 build detection is still absent.
7. **Live authority gates.** Observe vs Play, owner scope, single lease, cleanup verification and takeover are non-negotiable; no frontier advancement may bypass them.

## 6. Recommended next order

1. D1 Observe host end-to-end (unblocks R1, W101 observation, quest loop and real-frame multiradix).
2. Wire handlers with tests but no non-test caller (`ll-hook-reset`, subscriptions, fetch-quest commands, resident vitals).
3. Patch/build re-alignment S1 (build detection and drift ledger).
4. D3/D4 inside an owner-scoped live window.
5. D2 multiradix after D1 has a real frame source.
6. Installed-release parity, C#-only card decisions, and training-coverage work in parallel with disjoint paths.

## What this evidence does not prove

This is a static audit of committed specs, source paths and cited receipts at the current HEAD; `.local` receipts were read as records, not re-executed. It does not prove that any live gate will pass, that removed C# behaviour is recoverable without a port, that training corpora will improve outcomes, or that the proposed work is approved. No build, test, live session, capture, input, install or game action was run for this report.
