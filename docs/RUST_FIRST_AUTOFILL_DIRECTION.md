# Rust-canonical runtime and autofill direction

Status: direction document originally drafted at `18a9dd80`/`f553fb94`; canonical Rust autofill (`crates/maelstrom-core/src/skeleton_autofill.rs`, `f3fe1cf4`), `.mpck` pack cartridges Builds 1–5 (`3ece1abd`, `dcd7426d`), `PROP-TRACK-01` (`0f4f8207`), **94** `RustJobDeckHost` pipe commands, **44** native `rmcp` tools, and workspace-wide `0/0` GlassBox ratchets (`890c6193`) have since landed (see `docs/RUST_MIGRATION_PROGRESS.md` for live cutover gates).

## 1. Architecture statement

Rust is now the **canonical implementation target** for Maelstrom's runtime. Pure decisions, manifests, knowledge, replay, capture, audio, input ownership, scheduling, host pipe, Studio, tray and installer all have committed Rust implementations.

C# WinForms, the C# `JobDeckHost` named-pipe owner, `MaelstromSetup.exe` and supervised Python workers are **transitional shipped surfaces**, not the target architecture. The cutover is still in progress: the shipped interactive entry point is `MaelstromHomeForm`, the C# host still owns the user-facing 50-command pipe, and the C#/C-ABI live handle uses GDI while the Rust host uses WGC.

Do not describe Maelstrom as "already Rust-only deployed." Describe it as **Rust-canonical with C#/Python transitional front ends and tooling**. That is accurate to the code and preserves the migration gates in `docs/RUST_MIGRATION_PROGRESS.md`.

## 2. What is already Rust-native

| Area | Committed implementation |
| --- | --- |
| Capture / OCR / audio | `crates/maelstrom-platform/src/wgc_capture.rs`, `winrt_ocr.rs`, `wasapi_loopback.rs` (`WasapiLoopbackPump`, `ProcessAudioRing`, `goertzel_cue_energy`) |
| Input / safety | `input_lease.rs` (byte-0 OS lease), `safe_input_actuator.rs` (`SendInputScanCodeBackend`, `dispatch_verified_manifest_action`, `dispatch_guarded_relative_look`, `CursorLockGuard`, `verify_os_cleanup`), `ll_input_hooks.rs`, `focus_supervisor.rs` (`HardStopHotkeyGuard`) |
| Scheduling / host | `operation_scheduler.rs` (`DurableOperationScheduler`), `crates/maelstrom-core/src/durable_scheduler.rs`, `deck_pipe_server.rs` (`RustJobDeckHost`, 4-byte LE framing, 61 command names at the audited HEAD), `runner_main.rs` (`--serve-pipe`, `--run-host`) |
| Studio / tray / installer | `crates/maelstrom-ide/src/{lib.rs,studio_shell.rs}`, `crates/maelstrom-platform/src/{tray_host.rs,rust_installer.rs}` |
| Adapter / perception | `crates/maelstrom-core/src/adapter_manifest.rs` (`validate_live_qualification_ready`, `build_fact_definitions`, `resolve_inherited_skills`, `normalize_input_token`, `archetype_default_keymap`, `detect_3d_action_keymap_anomalies` at current HEAD), `crates/maelstrom-platform/src/adapter_sensors.rs` |
| Knowledge / replay | `crates/maelstrom-core/src/{knowledge_index.rs,decision_record.rs,mimicry.rs,routine_graph.rs}`, `crates/maelstrom-platform/src/{knowledge_db.rs,replay_index.rs}` |
| C ABI | `crates/maelstrom-ffi/src/lib.rs` exposes offline/live handles, CLI execution, UI-tree ingestion, telemetry and W101 evaluators |

## 3. What the Python autofill tool contributed

`tools/skeleton_autofill.py` (commit `29096ddc`) is stdlib-only and additive; it edits no manifest and adds no dependency. It was a **reference oracle**, not the canonical implementation, and was removed on 2026-12-02 once `crates/maelstrom-core/tests/autofill_python_parity.rs` recorded field-level parity.

Most of its behavior already exists in Rust:

- hold/click correlation → `mimicry::BindingDiscoveryEngine`
- token canonicalization → `adapter_manifest::normalize_input_token`, `BindingTrigger`
- candidate/verified/revision/provenance → `BindingStatus`, `FunctionBinding`, `SkeletonSlotState`, `ProvenanceOrigin`
- sensor kinds/validation → `SensorBinding`, `AdapterManifest::validate`
- entity/tool by-name and outgoing lookups → `knowledge_index::KnowledgeRevisionIndex`
- starter routine shape → `routine_graph::RoutineGraph` / `PrimitiveCommand` decomposition

Its genuinely new pieces are:

- labelled intents for arbitrary semantic actions, not just `MoveForward`/`Interact`;
- sensor-spec mining and deduplication from observations;
- repeated-action-sequence deck suggestions;
- observed-entity binding with explicit `unbound` reasons;
- a Candidate-only patch envelope with source-trace hash and limits.

## 4. Rust-native implementation suggestions

1. **Add one pure core module.** `crates/maelstrom-core/src/skeleton_autofill.rs`, registered in `lib.rs`. Keep it allocation-bounded and dependency-free beyond existing `alloc`/`serde`.

2. **Use existing domain types as outputs.** Bind candidates should be `FunctionBinding`/`SkeletonSlotState` with `Candidate` status and `ProvenanceOrigin::EmpiricalLiveObservation`; sensors should be `SensorBinding`; decks should be `RoutineGraph`/`RoutineNode`; knowledge lookups should be `KnowledgeRevisionIndex::borrow_by_name`/`borrow_outgoing`.

3. **Use `GenericDemonstrationTrace` as the canonical input.** Its `ObservationSnapshot` lacks entities, sensors, intents and deck IDs. Carry those as a side-channel `SkeletonAutofillMeta` alongside the trace instead of breaking the existing serde shape. A compatibility loader may map the Python JSON envelope for parity tests.

4. **Add a DB→index builder beside the existing compiler.** `knowledge_db::build_knowledge_revision_index(db_path, game_id, pack_revision) -> KnowledgeRevisionIndex` would connect `build_knowledge_db` to the runtime index without adding SQLite to core.

5. **Expose one command surface each.** A `"autofill-skeleton"` arm in `RustJobDeckHost`, one MCP tool, one runner CLI flag. Do not create a second host or a separate controller.

6. **Emit patches, never mutate packs.** The module returns `Candidate` patch data; a human or coordinator admits it. Never write `games/minecraft/manifest.json` from the autofill path and never promote to `Verified` automatically.

7. **Verify before promotion.** Feed generated candidates through `decision_record::rank_eligible_candidates`/`replay_with_weights` and the replay scorecard. Unknown segments stay unpopulated with a reason.

8. **Do not add a hash crate for parity.** No `sha2` dependency is present in the workspace. Omit the source hash from the canonical Rust patch or mark exact Python hash parity as an explicit open item.

9. **Keep Python tools as test oracles.** (`tools/skeleton_autofill.py` met this condition and was removed 2026-12-02.) `tools/game_knowledge_index.py`, `tools/game_knowledge_db.py` and `tools/game_knowledge_query.py` remain useful for schema/behavior comparison until the Rust module and DB→index builder pass parity fixtures.

## 5. Drift resolution status

- `docs/PRODUCT.md`, `docs/INDEX.md`, `docs/ADR_MAELSTROM_INDEPENDENT.md` and `docs/coordination/results/RUST-PORT-AUDIT-30.md` now frame Rust as canonical and C#/Python interactive hosts as transitional surfaces.
- `docs/coordination/PROPOSED_CHANGES.md` and `docs/RUST_MIGRATION_PROGRESS.md` are synced to **94** `RustJobDeckHost` commands and **44** `rmcp` tools.
- `python tools/local_gate.py --audit` passes with `0` unstamped commits, and `tools/glassbox_baseline.json` is ratcheted to `unwrap_expect = 0` and `undocumented_unsafe = 0` across all 8 workspace crates.
- Studio `GameSwitcher` and `ArbiterTelemetry` panes sync live over `RustJobDeckHost` (`83e15dd2`), and `maelstrom_create_live` uses `WgcOrGdiScreenCapturer` (`e1b3261b`); live W101 Gap 4 qualification remains gated on owner-authorized `WinSta0\Default` runs.

## 6. Gate for the future Rust module

A separate claim and build slot are required. Completion means: pure core module with tests, no new production dependency, scoped `cargo test`, format/analyzer checks, local gate on staged files, and an explicit note that no live qualification or automatic promotion was performed.
