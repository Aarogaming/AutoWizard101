# W101-FALLBACK-AUDIT-01 — graceful fallback / degradation: what exists, what is missing

Date: 2026-11-24. Scope: offline code and doc audit plus one new pure-policy component. No live gameplay, no game input,
no memory reads. Nothing here was exercised against a running Wizard101; the new component is tested with synthetic signals only.

## Trigger

The client was patched (new image hash `12fe6958…`, not in any reviewed set). The question "does Maelstrom degrade gracefully
when its memory/UI profile no longer applies" had no single answer in the repo, so this audit collects it.

## What exists (verified in code)

| Piece | Where | What it really does |
|---|---|---|
| Three-tier enum + drift counter | `crates/maelstrom-core/src/ontology.rs` (`DegradationTier`, `record_drift_observation`) | One input only: drift > tolerance. 1 fault → Tier 1, 2 faults → Tier 2. Tier 2 is **not** latched; one clean read resets the count; NaN counts as clean. Nothing reads the tier. |
| Rollout hazard margin per tier | `predictive_rollout.rs` | Widens margins 1.0/1.5/2.0 by a tier the **caller sets by hand**. No caller derives it from health. |
| Null telemetry provider | `W101TelemetryProvider.cs` | `NullW101TelemetryProvider` is the default; `TryGetTelemetry` returns false when observation is not allowed, stale, or invalid. This is a real "memory off → UI only" seam, but it is toggled by policy (`W101InteractionPolicy.IsProcessObservationAllowed`), never by build identity. |
| Build allowlist, fail-closed | `tools/w101_ui_tree.py` `profile_for()`, C# `W101BuildHashCheck` | Unknown hash → `client-build-unreviewed`. The two lists are drift-checked by `tools/w101_ui_profile_self_check.py`. |
| Idle failsafe / input recovery | `W101IdleFailsafe.cs`, `GameInputRecovery.cs` | Real, tested cleanup-and-latch for owned routines. Cleanup concern, not perception fallback. |
| Pause/resume, user takeover | `maelstrom-core/dispatch_supervisor.rs`, `AGENTS.md` NORMAL/SAFE modes | Real dispatch gating. Independent of the tier ladder. |
| Startup self-checks | `W101BuildHashCheck`, `W101ClientSettings`, `W101VerifyUiCommand`, `tools/w101_verify_memory_outbound.py` | Produce the facts a ladder would need. Not wired to the CLI yet (MaelstromCli.cs carries others' uncommitted work). |

## What the docs claim that the code does not do

1. `docs/W101_MEMORY_AND_SCREEN_TRANSLATION_20261110.md` ("Fallback Invariant"): "If a game patch updates memory offsets before they
   are remapped, Maelstrom gracefully falls back to template matching … without breaking routine execution."
   - **Not true today.** On an unreviewed build `W101FactsCycle` throws `InvalidOperationException("client-build-unreviewed")` and
     `W101PerceptionProvider.ReadAsync` has no catch. The result is a hard stop of that observation, not a switch of method.
   - `CombatUtils.cs` (legacy screenshot template matching via `ImageFinder`) does exist, but it is a legacy `Util` used from
     `HalfangFarmingBot.cs`; it is not behind `IGamePerceptionProvider`. `tools/vision_combat_adapter.py` is referenced only by its own test.
2. `docs/architecture/LANGUAGE_ALLOCATION_AND_WORKFLOWS.md` and `docs/EPISTEMIC_RUNTIME_HARDENING.md` §6 already carry honest "Today"
   notes; this audit agrees with them and adds the build-hash and perception-wiring gaps above.

## Gap matrix

| Capability | State |
|---|---|
| Tier type | have (Rust enum) |
| Tier derived from build identity | **missing → added in C# by this change (policy only, not wired)** |
| Tier derived from memory verification | **missing → added (same)** |
| Tier derived from UI / client-settings verification | **missing → added (same)** |
| Latch on hard-stop / uncertain cleanup / repeated drift until operator release | **missing → added (same)**; Rust ladder still does not latch |
| Hysteresis (several clean evaluations before restoring Full) | **missing → added (same)** |
| Non-finite drift treated as a fault | **missing → added in the controller**; Rust `record_drift_observation` still treats NaN as clean |
| Perception provider that **switches** to a template/visual path on an unreviewed build | **missing** (hard fail today) |
| Anything that consumes the tier to restrict action | **missing** (no host code reads either the Rust tier or the new C# decision) |
| Tier 2 side effects (lease release, replay-trace snapshot, safe park) | **missing**; safe-park would be live game input and needs its own scope |
| Startup sequence that runs the checks and feeds the controller | **missing** (blocked on CLI wiring) |
| Rust/C# single source of truth for the ladder | **missing**; two definitions now exist and are not drift-checked |

## What this change adds

`ProjectMaelstrom/ProjectMaelstrom/Utilities/W101FallbackLadder.cs`: `W101FallbackController`, `W101FallbackSignals`, `W101FallbackDecision`,
`W101FallbackTier` (Full / Degraded / SafeHalt). Pure policy: takes the self-check results and runtime safety state, returns a tier and what each
subsystem may still rely on (`MemoryTelemetryAllowed`, `UiPerceptionUsable`, `DispatchAllowed`). It grants nothing; `GameInputLease` and the dispatch
supervisor still gate every action, and this can only make them stricter.

Design choices worth reviewing:

- Unchecked is not healthy: a fresh controller with no checks run is SafeHalt (`no-verified-perception`), not Full. That is the "validate on summons" behaviour.
- A reviewed build hash does **not** imply verified memory (`W101BuildHashCheck` says so itself), so Full also needs `MemoryVerified == true`.
- No verified perception channel at all is SafeHalt, not "best effort".
- `Degraded` with a broken UI but verified memory sets `DispatchAllowed = false`, because click targets come from the UI path.
- Hard-stop, uncertain cleanup and two drift faults latch until `OperatorRelease()`; release cannot clear a signal that is still asserted.
- Improving takes 3 consecutive better evaluations and lands on the worst reading in the window; worsening is immediate.

Tests: `W101FallbackLadderTests.cs`, 21 cases, all synthetic. Format and analyzers clean for the two new files.

## Not verified / open

- No live check. All inputs are fabricated records.
- The Rust `DegradationTier` and the C# `W101FallbackTier` are separate; porting the controller into `maelstrom-core` (the preferred home for decision
  logic) is deferred because `crates/maelstrom-core/src/lib.rs` carries other agents' uncommitted module registrations.
- The test project's `-warnaserror` build was red from two xUnit1031 errors in `W101AdapterAdmissionTests.cs` (blocking `.GetAwaiter().GetResult()`
  at lines 41 and 52). Fixed in a separate commit by making those two tests async; the filtered run is now green with `-warnaserror`.
- A Ghidra re-analysis of the patched client was attempted for the patch differ and **failed**: the headless import aborted with
  `AssertException: Can't checkpoint with locked buffers` after the `DemangledVariable` errors, no program was saved, and the decompile stage then
  aborted with "program file(s) not found". No new-build decompile exists, so no diff against the new build has been produced.
  A retry on 2026-11-24 with the Microsoft demangler disabled (Java prescript) ran about 50 minutes and failed with the same
  `Can't checkpoint with locked buffers` error. The prescript also logged `Address Table Analyzer could not be found for this program`, so the
  address-table disable did not take effect and cannot be ruled in or out as the cause. No program was saved. Not retried again.

## Follow-up: self-challenging recognition (`W101RecognitionChallenger`)

Added on request ("challenge its findings, try to prove itself wrong, always checking"). Pure policy, synthetic tests only (22), not wired to any
live recognizer, because no recognizer other than the UI tree exists behind the perception contract yet.

Each evaluation re-runs every challenge from scratch: stale or future-dated readings are discarded; implausible values are discarded (all implausible is
Refuted); any disagreement between fresh channels is Contested and no value is picked; an illegal transition from the last corroborated value is
Contested; a false implied consequence is Refuted, and an uncheckable one is reported as untested rather than passed; agreement counts only across
channels with disjoint declared dependencies (one channel reporting twice, or two channels sharing a layout profile, is Unverified); confidence is a
noisy-OR over independent supporters capped at 0.99; `TrustedValue` expires after `ReverifyAfterMs` unless re-corroborated.
`W101FallbackController.RecordFault()` lets a contested or refuted verdict count as a drift fault.

Limit: independence is only as good as the declared dependencies. Two channels that both rely on something nobody declared will still look independent.

## Follow-up: first real two-channel fact (`client.loading`)

`tools/w101_memory_claims.py` (memory side, from `read_game_client_lifecycle_state`) and `W101ChannelClaims.cs` (UI-tree side, from
`W101UiTreeResult.Loading`) emit claims for one shared fact, `client.loading`, so `W101RecognitionChallenger` has two real channels to cross-check.
Tests: 6 Python, 14 C# (including a shared wire-format string that both languages assert), all synthetic.

- Memory speaks only for unambiguous states (`in-zone` → not loading; `loading`, `zone-transition` → loading). Every other state gives no claim.
- Each channel stays silent when its own preconditions fail (UI: not observed, cleanup/hook unconfirmed, or no loading value).
- Malformed JSON claim lists throw; they are not skipped.
- Dependencies are declared per channel (`memory.gameclient-state-offset`, `ui-tree.root-signature`). Build identity is left to the fallback ladder.
- Confidence 0.8 on both channels is an uncalibrated placeholder, not a measurement. Staleness (2 cycles) and trust lifetime (3 cycles) come from the
  5 s facts-cycle cadence, not from measurement.
- **Unproven assumption:** that the UI tree's loading flag is true during `zone-transition`. If wrong, the live outcome would be a contested fact. Never
  run live; Gate 1-3 only. Nothing calls these adapters from the runtime yet.

## Follow-up: loader validation, graceful perception rejection, startup self-check, hypothesis ledger

All offline, synthetic tests only; nothing here touches a live client. Commits `3bd69de7` (C#) and `984c53e4` (Python).

- `W101PackAdapterLoader.ParseActions` validates the pack action table itself (schema 2, exactly `id/title/key/duration_ms`, id and key patterns, 1-1000 ms,
  1 MiB and 128-action limits) and throws `InvalidDataException` instead of skipping bad entries. It mirrors only the action rules of
  `tools/game_packs.py validate_pack`; other manifest fields remain the Python validator's job. A string `schema_version` used to throw the wrong exception type; fixed.
- `W101PerceptionProvider.ReadFromAsync` turns the six fixed compatibility codes (`client-build-unreviewed`, `root-signature-unavailable`,
  `root-instruction-changed`, `scratch-signature-unavailable`, `dependency-unavailable`, `ui-observation-unavailable`) into a rejected perception result so
  `verify-ui` and the ladder can act on it. Every other exception, including other `InvalidOperationException` messages, still propagates.
- `W101StartupSelfCheck.RunAsync` composes check-hash, verify-settings, verify-ui and an optional injected verify-memory into `W101FallbackController`. A step
  that throws is recorded and treated as not verified, never healthy; the later steps still run. **It is not wired to the CLI** (`MaelstromCli.cs` carries
  other agents' uncommitted changes), so nothing calls it at startup yet. Memory verification stays unverified until a caller injects the Python reader.
- `tools/w101_hypothesis_ledger.py`: each changed, removed or added function in the update-hash diff becomes an open hypothesis. It never runs an investigation,
  offers work only when the caller says investigations are permitted, and never promotes a build. `holds` needs a recorded falsification attempt and
  evidence; settled results can be reopened; a hand-edited file cannot claim a refused result; a build with no hypotheses is reported as not clear.
  `update_hash_pipeline.pending` omits `added` findings, so feed the ledger the full `diff_builds` output.

Still open: Ghidra analysis of the patched client had not produced a decompile when this was written, so no real diff or ledger entries exist for build
`12fe6958...`; that build remains owner-accepted, not reviewed.

## Follow-up: patched-client Ghidra import and first diff (build `12fe6958...`, 2026-11-25)

The earlier "failed, not retried" status above is superseded. A third attempt split the work: import with no analysis (succeeded and saved), then
analysis with three stock analyzers off (`Demangler Microsoft`, `Create Address Tables`, `Decompiler Switch Analysis`, named from the program's own
analyzer list; the previous attempt's name for the address-table analyzer was wrong), then a decompile of the qualified functions (3,085 functions,
24 MB, saved outside the repo in the Ghidra tools projects folder). The cause of the earlier crash is not proven; disabling the switch analyzer is the
change that coincided with success.

Research diff against the old reviewed exports (1,029 functions): `w101_update_hash_pipeline.py` reports 0 matched, 1,026 changed, 3 not in the new
export, which is not meaningful: the differ compares raw text, and Ghidra names functions and data by address (`FUN_...`, `DAT_...`), so nothing can
match across two real builds. A throwaway comparison that normalizes those names and addresses gave **557 structurally identical, 469 changed, 3 not
in the new export**. Treat that as evidence only: the analysis settings differ from the old run (switch analysis is off now), so some of the 469 may be
noise, and "not in the new export" may only mean outside that export's function set. Among the changed functions are 41 `GameClient` methods, the
class the lifecycle-state memory offset is read from, so keeping memory telemetry off for this build is supported.

Not done: the 472 changed or missing functions are open hypotheses in a local ledger (`.local/hypothesis-ledger-12fe6958.json`, git-ignored); none is
investigated. `tools/w101_build_diff.py` has another agent's uncommitted edits that remove its address normalization, so it was left alone; whether
`matched` should mean normalized-identical is that agent's call. Build `12fe6958...` remains owner-accepted, not reviewed. Cleanup: the four failed
Ghidra projects were deleted (about 1 MB each, no saved program); project `patch-12fe6958-e` (1.7 GB, analyzed program) is kept.
