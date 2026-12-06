# W101 patch/build re-alignment — remaining C#/Python versus Rust coverage audit

Status: **audit report only**. No source edit, build, dependency add, install, live session, capture, input, allowlist change or game-file write was performed. Prepared 2026-12-02 at HEAD `f11fd0fd`, under claim `CORE-W101-PATCH-RUST-COVERAGE-01`.

Scope: the W101 patch/build re-alignment slice — client-build detection, reviewed-build admission, hook signature pre-screen, patch history, hypothesis/decompile diffing, and the UI-tree/memory readers used to interpret a fresh client. Gameplay routines, minigames, WinForms forms and the general installer are **out of scope** and need a separate audit.

## Method

For each C# or Python file in the slice, I checked (a) the file's own docstring/comment for its role, (b) whether a Rust file with the same function exists in `crates/`, and (c) whether it is named as a slice of `docs/coordination/drafts/PROP-W101-BUILD-REALIGN-01.md`. Status labels:

- **Direct Rust replacement exists** — a Rust implementation with recorded parity; the C#/Python file is a retirement candidate, but is not retired until gates pass.
- **Rust work landed but uncommitted** — another lane's staged work; not owned by this audit and not counted as released.
- **Lined up in the proposal** — named as a future slice, no Rust file present today.
- **No replacement lined up** — no Rust file and no proposal slice that directly replaces it.

## 1. Already covered by Rust (retirement candidates, not retired)

| C#/Python file | Role | Rust counterpart | Evidence / remaining gate |
| --- | --- | --- | --- |
| `tools/w101_hook_signature_scan.py` | Offline PE hook signature pre-screen | `crates/maelstrom-platform/src/client_preflight.rs` | 4/4 module tests and parity on the installed client (`signatures-match`, 1/1); `maelstrom-runner --preflight`. File image is not loaded image; r13 profile only. |
| `tools/w101_identity.py` (bounded identity decoder) | Client registry identity lookup | `decode_client_registry_identity` in `crates/maelstrom-w101/src/memory_decoders.rs` | Decoder-level parity only; live reader orchestration and the Python `tools/probe_wizard_identity_live.py` driver have no Rust equivalent. |
| `tools/w101_pose_reader.py` (decoders) | Actor pose, moving-pose delta, MSVC string | `decode_actor_pose`, `validate_moving_pose_delta`, `decode_msvc_string` in `crates/maelstrom-w101/src/memory_decoders.rs` | Decoder-level only; the live hook cycle is covered by `crates/maelstrom-platform/src/scoped_hook.rs`, but a full live read is still unqualified. |
| `tools/w101_zone_reader.py` (decoder) | Client zone string | `decode_client_zone` in `crates/maelstrom-w101/src/memory_decoders.rs` | Decoder-level only. |
| `tools/w101_duel_reader.py` (decoder) | Duel struct | `decode_duel_struct` in `crates/maelstrom-w101/src/memory_decoders.rs` | Decoder-level only. |
| `tools/adapter_manifest.py` | Manifest validation | `crates/maelstrom-core/src/adapter_manifest.rs` | Rust validator and tests cover schema/pin rules; C# `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs` still projects manifests into the WinForms runtime. |
| `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101BuildHashCheck.cs` (hash computation/pin only) | Reviewed-build and owner-accepted lists | `crates/maelstrom-core/src/adapter_manifest.rs` (`pin_build_fingerprint`) and `crates/maelstrom-platform/src/client_preflight.rs` (`pin_manifest_from_executable`) | Only the fingerprint/pin mechanics are covered. The reviewed-versus-owner-accepted registry, profile names and per-build notes have **no** Rust model yet. |

## 2. Rust work landed but uncommitted (other lane)

| Python file | Rust work observed | Boundary |
| --- | --- | --- |
| `tools/w101_hypothesis_ledger.py` | `crates/maelstrom-core/src/hypothesis_ledger.rs`, `crates/maelstrom-core/src/lib.rs` and `crates/maelstrom-core/tests/hypothesis_ledger_parity.rs` are **staged, not committed** at the time of this audit. The module header identifies itself as slice S2 of `PROP-W101-BUILD-REALIGN-01` and the test is a differential parity test against the Python oracle. | This audit did not modify, stage or review those files beyond reading their headers. Treat as in-progress, not released; do not double-claim. |

No other S1–S4 file is present: there is no crates/maelstrom-platform/src/client_build.rs, no crates/maelstrom-platform/src/build_diff.rs, no crates/maelstrom-w101/src/layout_candidate.rs and no crates/maelstrom-core/src/build_diff.rs in the checkout.

## 3. Lined up in the proposal but not implemented

| C#/Python file | Role | Proposed slice | What is still missing |
| --- | --- | --- | --- |
| `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101PatchHistory.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromCli.cs` (`patch-history`), `ProjectMaelstrom/ProjectMaelstrom/ToolCenterForm.cs` (`Scan Patch History`) | Install snapshot, added/removed/changed files, allowlisted video settings | S1 (proposed crates/maelstrom-platform/src/client_build.rs) | No Rust install scanner, snapshot store or drift ledger; no Rust CLI/tool-center surface. |
| `tools/w101_build_diff.py`, `tools/w101_update_hash_pipeline.py` | Decompile structural diff and review report | S2 (proposed crates/maelstrom-platform/src/build_diff.rs) | No Rust parser/normalizer for Ghidra export headers; only the ledger half has staged work. |
| `tools/post_patch_gate.py` | Offline composition of hash, PE pre-screen, preflight, ledger, wizdiff/update-hash and smoke | S1 + S2 + S4 | No Rust composer; the Rust pieces it would call are only partly present. |
| `tools/w101_ui_tree.py` | Full live UI-tree worker and control binding | S5, relying on `crates/maelstrom-platform/src/scoped_hook.rs` + `crates/maelstrom-w101/src/memory_decoders.rs` | No direct Rust operation-level replacement. Removing the Python worker needs a supervised paired live re-qualification, not just a port. |
| `tools/wizard101_hub.py`, `tools/wizdiff_adapter.py` | Offline wiztype/wizdiff wrappers | S4 (instruction fingerprints only) | S4 does not replace the wrapper surface or the wiztype/wizdiff input producers. |
| `tools/w101_ui_common.py` (profile constants) | Per-build hook bytes, scratch size, image hashes | S1 (build registry) | Rust `crates/maelstrom-platform/src/client_preflight.rs` carries the r13 constants only; the archived r15 profile and the profile mapping are not in Rust. |

## 4. No direct Rust replacement lined up

These are the actual gaps for this slice. "No replacement lined up" means neither a Rust file nor a named proposal slice that directly replaces this file's job.

### 4.1 C# build admission and startup verification

- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101BuildHashCheck.cs` — reviewed/owner-accepted lists, `Check()` result and messages. Rust has pin mechanics but no reviewed-build registry with statuses, notes or profile mapping. S1 names a build registry but not the C# admission API.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101CheckHashCommand.cs` — outbound live check-hash. Rust has `verify_target_identity`, window enumeration and preflight hash, but no command-level wrapper with the same result shape.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101StartupSelfCheck.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101FallbackLadder.cs` — startup verification sequence and degrade ladder. No Rust equivalent; the proposal covers drift verdicts, not the startup orchestration.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101VerifyUiCommand.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101VerifySettingsCommand.cs` — outbound live verification steps. No Rust equivalent.

### 4.2 C# UI-tree/combat digest gates

- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101UiTreeOperation.cs` — `SupportsClientImage`, six helper-file SHA pins, UI-tree result validation and layout selection. `crates/maelstrom-platform/src/scoped_hook.rs` and `crates/maelstrom-w101/src/memory_decoders.rs` cover pieces; no operation-level replacement, and S5 explicitly requires live re-qualification.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/WizwalkerOperation.cs` — gate that reuses `SupportsClientImage`. No Rust equivalent.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101CombatRuntime.cs` — `FieldReaderSha256`, `DuelReaderSha256`, layout IDs such as `deimos-12fe6958-draft`, candidate validation. Rust has combat decision logic but no memory-reader digest gate.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101CombatEntry.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101LiveBattleVisit.cs` — digest checks against the Python helper files before live reads. No Rust equivalent.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101FairgroundsUiScenes.cs` — UI signatures measured on live build `12fe6958`. No Rust equivalent; S3 proposes candidate offset generation, not scene signature registration.

### 4.3 C# build-specific wizard identity/profile

- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101FullWizardProfile.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101WizardBuildEvidence.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101WizardFacts.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101FullStatSheet.cs` — screenshot-backed wizard build profiles and build-specific facts. Rust `decode_client_registry_identity` covers the identity primitive, not the profile workflow.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101IdentityService.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101FindPointer.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101FindTracking.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101InspectCurrentWizard.cs` — identity/pointer discovery around a specific client build. No Rust replacement lined up.

### 4.4 Python reader configuration and live probes

- `tools/w101_combat_reader.py` — `_LAYOUTS` table, nine field offsets, type stubs and `read_combat_fields`. Rust `crates/maelstrom-w101/src/memory_decoders.rs` has pose/zone/duel/identity decoders, **not** a combat field reader. S3 generates candidate layouts from type dumps but does not replace the reader.
- `tools/w101_layout_self_check.py` — offline `_LAYOUTS` consistency check (`--verify-memory`). No Rust equivalent.
- `tools/w101_verify_memory_outbound.py` — live GameClient lifecycle read (`--verify-memory`). No Rust equivalent.
- `tools/w101_ui_profile_self_check.py` — cross-language drift guard between Python `profile_for()` and C# `W101BuildHashCheck`. No Rust equivalent; a Rust build registry would eventually make this guard obsolete, but no slice owns it.
- `tools/probe_wizard_identity_live.py` — live identity probe driver. Decoder exists in Rust, driver does not.
- `tools/w101_bg_facts.py` — target contract keys including `image_sha256`. No Rust replacement lined up.

### 4.5 Policy surfaces

- `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101InteractionPolicy.cs` and `ProjectMaelstrom/ProjectMaelstrom/Utilities/ToolIntegrationService.cs` — policy classification of process-memory observation tools. `crates/maelstrom-platform/src/telemetry_oracle.rs` contains the opt-in read-only policy, but not the full tool classification/integration surface.
- `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs` — C# manifest projection. Rust `crates/maelstrom-core/src/adapter_manifest.rs` covers validation; the WinForms projection has no direct replacement outside the Studio/pipe migration.

## 5. Prioritized gaps for the next bounded tasks

1. **Rust reviewed-build registry and admission result** — replaces the status/notes/profile data in `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101BuildHashCheck.cs` and the drift guard in `tools/w101_ui_profile_self_check.py`; smallest prerequisite for retiring C# hash admission.
2. **Rust combat field reader + layout self-check** — `tools/w101_combat_reader.py` has no Rust reader at all; S3 only proposes candidate generation. This is the largest unlined gap in the memory/UI-tree path.
3. **Rust startup verification/fallback orchestration** — `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101StartupSelfCheck.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101FallbackLadder.cs`, both the two Verify command files and `tools/w101_verify_memory_outbound.py` have no counterpart.
4. **Rust operation-level UI-tree admission** — `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101UiTreeOperation.cs` and its digest gates need a live re-qualification task, not a textual port.
5. **Rust wrapper for wiztype/wizdiff inputs** — S4 covers instruction fingerprints only; `tools/wizard101_hub.py` and `tools/wizdiff_adapter.py` remain.

## 6. Repo state and evidence limits

- `python tools/check_project_board.py --allow-missing-local --strict-claims` → exit 0.
- `python tools/check_claim_evidence.py --strict` → exit 1 with 9 "owned path not committed" violations on other lanes' dirty shared files; none names a file owned by this audit.
- `python tools/check_response_format.py --strict` → 2 marked, 0 warnings; `python tools/check_text_encoding.py --quiet` → 0 violations.
- Another lane has staged `crates/maelstrom-core/src/hypothesis_ledger.rs`, `crates/maelstrom-core/src/lib.rs` and `crates/maelstrom-core/tests/hypothesis_ledger_parity.rs`. This audit did not alter, stage or commit them.
- `docs/coordination/PROPOSED_CHANGES.md` remains dirty with several lanes' register entries, including the short `PROP-W101-BUILD-REALIGN-01` entry.

## What this evidence does not prove

This is a static inventory of file roles and committed/staged Rust paths at HEAD `f11fd0fd`. It does not prove that any listed replacement is behaviorally complete, that staged work will pass review, that a live read or dispatch is qualified, or that retiring any C#/Python file is safe. No build, test suite, live process, capture, input, install or game action was run for this audit.
