# Best-case plan — Rust runner ↔ C# telemetry integration (2026-11-25)

Owner/scope: root (offline `crates/` + `tools/` work); coordinator owns the build slot and
all live runs. Live authority: Claude's `ProjectMaelstrom.exe --cli` session is the **sole
hook/controller** on build `12fe6958…`. Backend reference: `tools/backend_brief.py` on the
current registry reports build `12fe6958…` (owner-accepted, unreviewed), last observation
`inputCount=0`, `liveQualified=false`, `cleanupConfirmed=true`.

## Decision: sequence 2 → 1 → 3(offline prep), not 1 first

Option 2 is the fail-closed prerequisite: it needs no Cargo change, no hook, no live contact,
and tells us *before* any integration whether the installed build is the accepted one. Option 1
then consumes read-only host telemetry without ever becoming a second hook owner. Option 3's
combat qualification stays entirely in the coordinator build slot.

## Phase 2 — passive Rust PE / process diagnostics (`maelstrom-platform`)

- **What:** port `tools/w101_hook_signature_scan.py`'s read-only checks into
  `crates/maelstrom-platform`: read-only process/module metadata (`OpenProcess` query rights),
  on-disk SHA-256, and the three hook-signature checks (root pattern unique, entry bytes equal,
  scratch pattern unique non-overlapping). Expose a `fail-closed` preflight used by
  `maelstrom-runner --status`/startup.
- **Why first:** no Cargo.toml edit, no new dependency, no hook, no client write; makes every
  later live step conditional on an accepted build. The Python scanner's stated limits carry
  over unchanged (file image ≠ loaded image; byte-identical signature ≠ same semantics).
- **Paths:** `crates/maelstrom-platform/src/` (new module + runner wiring), tests. `tools/`
  scanner stays the reference oracle.
- **Safeguards:** Compare against the backend registry's `environment.client_build` via
  `context()`; refuse on mismatch or unknown hash. No `WriteProcessMemory`, no hook install,
  no `OpenProcess` all-access.
- **Verify:** Rust unit tests on synthetic PE bytes (match/no-match/duplicate/overlap); parity
  against `w101_hook_signature_scan.py` on the installed binary; `--status` output.
- **DoD:** runner refuses an unreviewed build before any tick; zero live calls in tests.

## Phase 1 — fusion telemetry bridge (`crates/` only)

- **What:** add existing workspace crate `maelstrom-fallback` as a dep of `maelstrom-platform`
  (verified **no cycle**: fallback → core+w101 only) and wire `MaelstromNativeBridge` /
  `NativeHostState::from_snapshot_json` into `PlatformRuntimeRunner`. Add CLI
  `--host-root <dir>` / `--snapshot-file <path>` so ticks ingest C# `JobDeckHost` snapshots
  read-only, populating `current_pose`, `zone_name`, `wizard_school`, `potions`, `native_idle`,
  `combat_active`. Fuse with `VisualReflexEngine` + `combat_hand_vision` as candidate facts.
- **Why:** closes the observed gap without a second hook. `ProjectMaelstrom.exe` stays sole
  owner; Rust only reads a fresh, schema-1, identity-gated snapshot.
- **Preconditions:** Phase 2 passes; owner approves the Cargo.toml change (first-party dep,
  no new external dependency).
- **Safeguards:** strict `schemaVersion==1`, freshness window, `wizard_subject` identity gate;
  snapshot JSON bounded; no auto-start of a controller; SAFE mode respected.
- **Verify:** offline replay (`autonomy_replay.rs`) with recorded snapshots; parity test that
  the same snapshot yields identical fields in C# and Rust; `--dry-run` ticks.
- **DoD:** a recorded C# snapshot drives a Rust tick with populated pose/zone/school/potions;
  no live hook was created.

## Phase 3 — offline qualification prep (deliverable only, no live/build-slot work)

- **What:** run `test_combat_layout_draft.py` + `w101_hook_signature_scan.py` offline, then
  write the exact paired-qualification runbook for the coordinator/Claude: which pin set,
  which build slot, which paired observations, which report fields prove qualification.
- **Why:** combat memory + pose telemetry cannot go live until the `deimos-12fe6958-draft`
  patch is reviewed/built/paired-qualified. We prepare; the coordinator decides and executes.
- **DoD:** runbook with commands, expected hashes, stop conditions and evidence template.

## Backend integration (all phases)

Bridge snapshots and preflight results feed `backend_adapter` → registry (`version` + events)
→ `context()` consumers. This keeps one source of truth; after a patch we update the adapter,
not each consumer. Broadcast stays the existing file-watch channel — no second IPC surface.

## Explicit exclusions

No second native hook or controller; no edit to the six SHA-256-pinned readers without a C#
rebuild in the coordinator slot; no live combat field reads; no unattended jobs; no packet/
network manipulation; no modification of installed game files; no live run without owner go.

Claims: `RUST-INTEGRATION-PLAN-01`.

## Phase 2 status — DONE (commit a4a64b7e)

- `crates/maelstrom-platform/src/client_preflight.rs`: pure-Rust PE section parser, wildcard
  pattern matcher, three signature checks, pure-Rust SHA-256 (no new dependency).
- `maelstrom-runner --preflight <exe> [--expect-hash <sha256>]` prints and fails closed.
- Verification: 4/4 module tests + 71/71 platform lib tests; parity with
  `w101_hook_signature_scan.py` on the installed client (`signatures-match`, 1/1 matches);
  good hash exit 0, wrong hash exit 1.
- Limits unchanged: file image ≠ loaded image; signature equality ≠ semantics; r13 profile only.
- Note: `cargo fmt -p maelstrom-platform` touched other agents' in-progress files; only my
  hunks were staged/committed (verified 373 insertions, 0 deletions in the commit).

Next: Phase 1 (needs owner approval for the Cargo.toml first-party dep).

## Phase 1 status — DONE (commit 7ed47ece)

- `maelstrom-platform` depends on the first-party workspace crate `maelstrom-fallback`
  (verified no cycle); no new external dependency.
- `maelstrom-fallback::maelstrom_bridge::ingest_snapshot_file` — bounded, read-only JSON
  ingestion through `NativeHostState` qualification + the pure `MaelstromAutonomyBridge`.
- `maelstrom-platform::host_telemetry` — `HostTelemetry` with zone/position/potions/native_idle/
  in_combat/proposed_intent; `apply(&mut PlatformRuntimeRunner)` sets only qualified fields
  (zone, potions). Wizard school remains engine config, never inferred.
- CLI: `maelstrom-runner --snapshot-file <path> [--host-root <dir>]`, no pipe/hook/input.
- Verification: 2/2 telemetry tests, full platform suite green, `cargo check --workspace` clean;
  CLI smoke populated zone=TheCommons, position=[10,20,30], potions=3, proposed_intent.
- Grouped handoff work also committed: `f7608cb5` (combat vision/deck/farming/goal-plan +
  platform wiring), `ba52881c` (Cargo.lock).
- Limits: saved snapshots only (no live pipe), no yaw invented from position, no live step.

## Phase 3 status — offline prep DONE (2026-11-25)

Runbook: `docs/PHASE3_12FE6958_QUALIFICATION_RUNBOOK.md`. Offline evidence: draft 30/30,
Python PE pre-screen `signatures-match`, Rust preflight parity (exit 0), ledger 458 holds /
10 broken / 4 investigating, current pin `2c4047bc…` matches. Exact coordinator steps:
apply 50-line patch → update `W101CombatRuntime.FieldReaderSha256` → reviewed UI-tree layout
selection (lines 617/1584) → rebuild in build slot → owner-scoped paired observation →
resolve hypotheses → promotion decision. No live/build-slot work by root.

## Vision fusion — DONE (commit above)

`maelstrom-platform::combat_fusion::fuse(host, frame, rects)` combines qualified host facts
(`HostTelemetry`) with `maelstrom-reflex::combat_hand_vision` candidates. Occupancy/castability
stay visual candidates; host `in_combat`/`native_idle` stay observed; disagreements become
reported conflicts (`visual-occupied-but-host-not-in-combat`, `native-idle-but-visual-occupied`,
`host-in-combat-but-no-visual-slots`) and are never silently resolved. 4/4 tests, including a
recorded-snapshot + synthetic-frame offline tick; workspace check clean. No live frame, hook
or input; wizard school remains engine config.
