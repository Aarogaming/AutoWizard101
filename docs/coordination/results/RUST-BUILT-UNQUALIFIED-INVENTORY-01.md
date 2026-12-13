# Rust built-but-unqualified inventory and Codex live deep-dive plan

Status: **inventory and proposed test plan only**. No build, test suite, live process access, capture, audio, input, install, dependency change or game action was performed. Prepared 2026-12-02 at HEAD `46a4d40f` under claim `CORE-RUST-UNQUALIFIED-INVENTORY-01`.

Purpose: separate Rust code that exists and has offline evidence from Rust code that has been qualified end-to-end live, so Codex can run a full-system deep dive instead of only benchmarks. The multiradix system is called out explicitly because its evidence is entirely offline today.

## Method and vocabulary

Sources: `docs/RUST_MIGRATION_PROGRESS.md` (landed slices and remaining gates), `docs/ROADMAP.md` (baseline and live stages R1–R3), `docs/coordination/LIVE_QUALIFICATION_RECORD.md` (receipts and verdicts), `docs/coordination/results/RUST-LIVE-RELEASE-62.md` (installed telemetry release), and the actual Rust module/command/MCP surfaces in `crates/`.

- **Qualified** means a live receipt exists for that specific behavior, with its own stated success condition. Fixture qualification is recorded as such and is not the same as real-game qualification.
- **Built / offline-gated** means source exists and has unit or offline E2E evidence, but no live receipt for that behavior.
- **Open** means the roadmap still lists the work. An "in_progress" migration tracker row is not a live qualification.

## 1. What is already qualified (do not double-list)

| Receipt | What it actually qualifies | Boundary |
|---|---|---|
| WIN-01..03, WIN-04-R1..WIN-06 | Rust window/target identity preflight, mismatch rejection, stale handle and PID rebinding | Disposable Win32 fixtures, no game input |
| WIN-SWITCH-01 | Host connect/label switching, differential fact and attribution reset | Disposable fixture with scaled native controls; pixel-only DPI transitions remain open |
| CAP-02 | WGC open/frame/close on an interactive desktop | Disposable 320×180 window; isolated desktop attempt BLOCKED |
| DOD-01..03 | Four admitted bindings in headless Godot gameplay, natural collision | Harness-supplied actions; not a game-trained policy |
| RUST-THREE-CLIENT-01 | 64-request polling and freshness across three private hosts | Pushed subscriptions and pending scheduler work OPEN |
| RUST-RELOAD-HOLDOUT-01 | Workspace reload with missing-workspace rejection and identical readbacks | No active subscribers during replacement |
| RUST-LABEL-PUSH-01, RUST-LABEL-SNAPSHOT-LATENCY-01 | Nonactivating label fixture, in-process Context subscriptions, capture-to-consumer latency, one fixture-conditioned scheduler operation | External persistent streams, production wait path, idempotency and restart OPEN |
| RUST-OCR-SUBSCRIBER-QUAL-01 | Paired W101 crop and separate disposable-window OCR fields | Subscriber synchronization FAIL; stale OCR replay observed |
| SIGNAL-FAULTS / BEACON-DUAL | Rust evaluator against fixture deals and two disposable headless windows | Python fixture coordinator; Rust MultiWindowEncounterArbiter integration OPEN |
| Installed telemetry release 62 | Installed capabilities/catalog/state/snapshot reads and one native scheduler observation with verified hook restoration | Read-only telemetry only; GUI and gameplay unqualified |

No receipt in this list establishes a full Rust end-to-end W101 session, a live MCP tool run against a game, or a live multiradix pipeline.

## 2. Built but unqualified — host, control plane and desktop

| Component / surface | Evidence today | Open live gate |
|---|---|---|
| `RustJobDeckHost` named pipe (`crates/maelstrom-platform/src/deck_pipe_server.rs`) | Offline E2E and selected live command rows (preflight, connect, snapshot, label) | Full command matrix, especially `shadow-record`, `onboard-*`, `leaf-execute-sequence`, `cleanup-verify` against a real game session |
| Native `rmcp` `MaelstromMcpServer` (`crates/maelstrom-platform/src/mcp_host.rs`) | Offline privilege-gated tool tests | `maelstrom-runner --serve-mcp` live Observe smoke (roadmap R1); live WGC + WASAPI + `evaluate-sensors` + `shadow-record` through MCP |
| Data service and subscriptions (`crates/maelstrom-core/src/data_service.rs`, `crates/maelstrom-platform/src/data_server.rs`) | Polling/freshness PASS; reload PASS | Pushed external subscriptions, stale/unknown preservation with a live provider, timestamped internal snapshot from the actual adapter (`W101-IDLE-DATA-FLOW` BLOCKED) |
| `StudioShellState`, Pack Workshop, Episode Timeline (`crates/maelstrom-ide/src/studio_shell.rs`, `crates/maelstrom-ide/src/lib.rs`) | Offline state and pipe tests; Studio preview rendered from fixtures | Full operator cycle from Rust Studio with zero WinForms fallback (roadmap R3) |
| `Win32TrayIcon` / `TrayHostController` | Built | Installed tray startup, long-duration observation, disconnect and reattachment |
| `crates/maelstrom-platform/src/rust_installer.rs`, `scripts/build_desktop_rust.ps1` | Built/packaged; an earlier embedded installer lifecycle passed | One clean install/uninstall cycle for the Rust installer (roadmap R2); retire `Installer/` afterward |
| FFI bridge (`crates/maelstrom-ffi/src/lib.rs`) | Offline 56/56 C# `DllImport` ABI parity | Live C#→Rust host migration; no second hook owner |
| `AdapterManifest` / `crates/maelstrom-platform/src/onboard_attach.rs` / `--onboard` | Fixture attach, `AttachPacket` fail-closed tests | Process-image attach to a real W101/Minecraft target with pinned fingerprint and Observe-to-Play promotion under owner scope |
| `preflight` / `crates/maelstrom-platform/src/win_edge_guards.rs` | Fixture PASS; HDR reported active on a live W101 target | Unequal per-monitor DPI, HDR toggle under load, UIPI elevation transitions |

## 3. Built but unqualified — capture, perception and audio

| Component | Evidence today | Open live gate |
|---|---|---|
| `crates/maelstrom-platform/src/wgc_capture.rs` / `WgcOrGdiScreenCapturer` | CAP-02 frame open/close; P1-REV3-GLOBES frame delivery PASS | First-frame race regression retest (`P1-FIRST-FRAME-RETEST` FAIL), sustained frame delivery, backpressure and age under real gameplay |
| `crates/maelstrom-platform/src/adapter_sensors.rs`, `evaluate-sensors`, ROI bindings | Offline sensor evaluation; live W101 HUD qualification FAIL (`P1-REV3-GLOBES`, wrong health/mana rectangles, missing energy ROI) | Locate orb centers from the exact sensor frame, return unknown on absent HUD, full-health/mana/energy agreement |
| `FoveatedSensorSupervisor`, `DeltaVisionGater`, `ContextBudget`, `HysteresisMonitor`, `find_template_bgra` (`crates/maelstrom-reflex/src/`) | Offline ZNCC/hysteresis/allostasis tests | Live WGC frame feed plus `minecraft-gui` scale verification; DPI/HDR/lighting perturbation with real frames |
| `crates/maelstrom-platform/src/winrt_ocr.rs` | Paired W101 crop and fixture-window OCR PASS | Full-screen game OCR after layout/DPI change, subscriber-synchronized delivery |
| `crates/maelstrom-platform/src/wasapi_loopback.rs`, `crates/maelstrom-w101/src/audio_cue.rs`, Goertzel cue detection | Offline cue tests; AUD-01 was the **C#** diagnostic | Rust-side per-PID process isolation, audiovisual synchronization, game-specific cue latency |
| Vision engine / pixel-only recognition | WIN-PIXELS-01 was the native C# path | Same named control after DPI/layout changes using the Rust path, with pixel-content verification |

## 4. Built but unqualified — scheduling, actuation and safety

| Component | Evidence today | Open live gate |
|---|---|---|
| `crates/maelstrom-platform/src/input_lease.rs` byte-0 lease, `SendInputScanCodeBackend`, relative mouse, `CursorLockGuard` | Dodge fixture actuation; lease-loss regression fixed in WIN-SWITCH retest | Real-game Play soak, pointer-lock behavior, user takeover, hard-stop keypress, cleanup after interruption |
| `HardStopHotkeyGuard`, `crates/maelstrom-core/src/dispatch_supervisor.rs` (SAFE/NORMAL, pause/stop latch, auto-resume guards) | Offline state-machine tests | Live focus loss, loading screen, mouse movement, sustained quiet and countdown before any resume |
| `DurableOperationScheduler`, `SessionPacingEnvelope`, `MisfirePolicy`, EDF, workflow_milestones.json | Fixture-conditioned one-step dispatch PASS | Scheduler-owned wait/resume across multiple real frames, idempotency, restart recovery, sustained throughput |
| `crates/maelstrom-platform/src/leaf_executor.rs`, `actuate-manifest-action`, `leaf-execute-sequence`, `--leaf-dry-run` | Dodge headless fixture | Continuous live W101 execution loop with verified pre/postconditions |
| `crates/maelstrom-platform/src/soak_harness.rs` Gremlin soak, panic key-release, RSS/handle monitor | Offline sandbox runs | Live soak with real key release verification |
| `LlHookThreadGuard` | Built | Live install/teardown under cancellation |
| `crates/maelstrom-core/src/plc_watchdog_supervisor.rs`, `CardScanSupervisor`, `dry_run_rungs_against_tags`, escalation/circuit breaker | Offline blocked-contact and coil-delta diagnostics | Live guarded card scan and escalation callout with real tags |

## 5. Built but unqualified — W101 client-side and game loops

| Component | Evidence today | Open live gate |
|---|---|---|
| `crates/maelstrom-platform/src/scoped_hook.rs` `ScopedHookTransaction`, `w101-scoped-hook-dryrun` | Offline in-memory install/read-back/restore only | Owner-scoped live hook install on a pinned W101 build with verified restoration and no leftover bytes |
| `crates/maelstrom-platform/src/client_memory.rs` `Win32ReadOnlyMemoryReader`; `crates/maelstrom-w101/src/memory_decoders.rs` pose/zone/duel/registry decoders | Unit tests; pipe/MCP surfaces exist but take raw caller-supplied addresses | Live address derivation, exact target identity binding, paired independent witness, freshness and subject ownership |
| `FishingSessionOrchestrator`, `GardeningSessionOrchestrator`, `evaluate_dance_game_exit` | Offline E2E in `crates/maelstrom-platform/tests/pure_rust_host_e2e.rs` | Individual fishing, multi-wizard gardening and pet-dance gates in the live curriculum |
| W101 combat/advisory path (`crates/maelstrom-platform/src/combat_fusion.rs`, `crates/maelstrom-w101/src/combat_turn_evaluator.rs`, `combat_coach`) | Offline evaluator/coach tests; evaluator exercised in Signal/Beacon fixtures | Current-build hand through terminal battle and journal advance with independent card identity and outcome evidence |
| Process-image reattach (`W101-REATTACH-147` precedent) | Explicit rebind was executed on the legacy C# path | Rust reattach after client restart with stale-fact invalidation and held-control recovery |

## 6. Built but unqualified — game-neutral engine, packs, WASM and simulation

| Component | Evidence today | Open live gate |
|---|---|---|
| `.mpck` pack/verify/inspect/diff/pack-workspace/convert-si, `WasmAdapterHost::invoke_capability_bytes`, three games' `.wat` sidecars | Offline `--mpck` E2E, cross-game WASM parity | Live cartridge-driven session: verify → inspect → invoke WASM → leaf execute → evidence receipt, with digest tamper rejection |
| `crates/maelstrom-core/src/universal_goal.rs` `UniversalGoal`, 12-verb `CapabilityVerb`, `BuildSpec`, `WorkspacePortfolioScheduler` | Offline kernel IR and decomposition tests | Multi-workspace portfolio execution on real targets, identity separation and energy/snack policies |
| `run_closed_loop_multi_game_dst` | 360 ticks/game; Dodge closed loop; W101 and Minecraft mock worlds and the `.mpck`/`LeafExecutor` step still open per roadmap O2.1 | Complete 1,000+ tick seeded faults per game, then use the simulator as a pre-live gate |
| `run_dst_fault_simulation`, `run_sandbox_soak` | Offline fault/sandbox runs | Correlate simulated fault schedule with a live fixture run |
| Minecraft/Dodge build-specs.json and intents.json, real compiled `.wasm` sidecars | Roadmap O1.1/O1.3 still open | Land offline acceptance first; live landmark arrival and sprint/sneak release afterward |

## 7. Built but unqualified — evidence, governance and multiradix

| Component | Evidence today | Open live gate |
|---|---|---|
| `crates/maelstrom-core/src/multi_radix_frame.rs` (`MultiRadixStateFrame`, ternary bit planes, codecs, Haar energy, RO/RW isolation), 64×64 patch-aligned Studio painter, `MaelstromMultiRadixSummary` FFI (`crates/maelstrom-ffi/src/lib.rs`) | Property/invariant tests (1,000 trials), Kani harnesses, offline Studio preview, FFI ABI parity | **Full live multiradix chain:** real capture frame → 64×64 projection → RO cell update / RW proposal → FFI summary → Studio render → replay/evidence record, with bit-exact scalar comparison and zero actuation authority |
| `replay_scorecard` via `xtask scorecard` / `--scorecard` / MCP `evaluate_replay_scorecard` | Offline fixture parity against `tools/replay_scorecard.py` | Score a real live session and verify verdicts against an independently reviewed receipt |
| `crates/maelstrom-core/src/conformal_drift.rs` `CardRecheckVerdict` / `DowngradeToNeedsRecheck` | Offline nominal/drift streams | Trigger from a real build change or sensor drift and observe the downgrade propagate to cards |
| `crates/maelstrom-core/src/hypothesis_ledger.rs` (S2) | Committed with Python-oracle differential parity | None by design — pure offline state machine; do not schedule a live test for it |
| `crates/maelstrom-platform/src/audit_chain.rs`, `crates/maelstrom-core/src/decision_record.rs`, `crates/maelstrom-platform/src/replay_index.rs`, `crates/maelstrom-core/src/repro_bundle.rs`, `crates/maelstrom-core/src/data_hub.rs` | Offline append/query/redaction tests | One live operation producing a hash-chained 5W1H+BDA record queryable in Studio, with redaction verified |
| `crates/maelstrom-core/src/ternary_hdc.rs` / `hdc-som-classify`, `crates/maelstrom-core/src/intelligence_ladder.rs` adjudication, `egress_policy_check`, `repro_redact_text`, `replay_purge_expired` | Offline candidate-fact and policy tests | Live event-gated use as advisory only; confirm zero actuation authority and LocalOnly egress |

## 8. Codex full-system deep-dive plan (proposed order)

Each phase needs a named owner scope, exact target identity, maximum duration, stop condition, single input owner, independent before/after verification and cleanup proof. No network manipulation, game-file writes, Crown Shop, volume change or unattended feeding/restart.

1. **D1 — Observe host end-to-end.** `preflight-window` → `adapter-pin-fingerprint` → `onboard-start` (Observe, dry_run) → WGC + WASAPI + `evaluate-sensors` + `shadow-record` → data service → external subscriber readback → `cleanup-verify`. Prove frame/audio timestamps, sensor `Unknown` handling and no input. This closes R1 and the `W101-IDLE-DATA-FLOW` blocker.
2. **D2 — Multiradix live chain.** Feed a real captured frame into the 64×64 projector; update RO cells and one RW proposal; call `maelstrom_propose_multi_radix_rw_slot` / `maelstrom_read_multi_radix_summary`; render the Studio preview; write a replay/evidence record. Prove bit-exact scalar/FFI summary parity, RO/RW isolation under live mutations, dirty-mask/Haar energy correctness, and that nothing in this chain can dispatch input.
3. **D3 — Scheduler and safety under interruption.** Staged `deck.step` with a real frame predicate; inject focus loss, loading screen, mouse movement, stale snapshot and user takeover; verify pause/countdown/resume rules, hard-stop, lease release and zero stuck keys.
4. **D4 — W101 client-side read path.** Pinned build → exact identity → `w101-decode-registry-identity` → one scoped hook install/read-back/restore with paired UI-tree and fresh-frame witness. Write-path step stays separately authorized and supervised.
5. **D5 — Cartridge-to-action chain.** `.mpck verify` → tamper rejection → `mpck-invoke-wasm` → `leaf-execute-sequence` on Dodge first, then a bounded W101 action → `evidence-chain-upsert` → `--scorecard`.
6. **D6 — Desktop lifecycle.** Fresh Rust install, tray startup, long-duration observation, disconnect/reattach, uninstall, data preservation. Closes R2/R3 partially.
7. **D7 — Game loop curriculum.** Pet Dance, fishing, gardening, multi-wizard portfolio and combat/journal gates only after D1–D6 pass and with per-run owner authorization.

Benchmarking remains valuable for throughput and latency but cannot substitute for these verdicts: a fast component that has never been observed against a real target is still unqualified.

## What this evidence does not prove

This inventory is a static cross-check of committed documentation and Rust surfaces at HEAD `46a4d40f`, plus the current live-qualification record. It does not prove that any listed component works live, that fixture results transfer to a real game, that multiradix behaves correctly with real frames, or that C#/Python can be retired. `docs/coordination/LIVE_QUALIFICATION_RECORD.md` is dirty in another lane and was read only; no receipts were added or edited. No build, test, live session, capture, input, install or game action was run for this inventory.
