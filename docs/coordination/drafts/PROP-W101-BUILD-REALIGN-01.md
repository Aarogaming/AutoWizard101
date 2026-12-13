# PROP-W101-BUILD-REALIGN-01 — Rust-native W101 patch/build re-alignment (proposed)

Status: **proposed** (`idea` → `audited` → `proposed`). This document is a technical decision record, not an approval, a claim for implementation, a build order or a live authorization. It authorizes no code change, dependency addition, build, install, game-process access, input, allowlist change or game-file write.

Date: 2026-12-02 · author: `local-agent` · workstream: `CORE-DELIVERY` · HEAD snapshot: `a2e69420`.

## 1. Repository audit (existing committed evidence)

| Area | Existing file | What it proves |
| --- | --- | --- |
| Read-only PE pre-screen | `crates/maelstrom-platform/src/client_preflight.rs` | Pure-Rust PE section parser, wildcard signature scan, SHA-256 digest and `pin_manifest_from_executable`; 4/4 module tests and parity with `tools/w101_hook_signature_scan.py` (`signatures-match`, 1/1 match per `docs/BEST_CASE_PLAN_RUST_INTEGRATION.md`). File image is not loaded image; signature equality is not semantics. |
| Fingerprint gate | `crates/maelstrom-core/src/adapter_manifest.rs`, `crates/maelstrom-core/src/virtual_patch.rs` | `pin_build_fingerprint`, `validate_live_qualification_ready` (fails closed on `"auto"`), pure-Rust `sha256_hex`, digest-bound `CandidatePatchSet` and `ReviewSelection::apply_approved_to_content` (applies only reviewed hunks). |
| Memory/UI-tree readers in Rust | `crates/maelstrom-w101/src/memory_decoders.rs`, `crates/maelstrom-platform/src/client_memory.rs`, `crates/maelstrom-platform/src/scoped_hook.rs` | Bounded equality-fenced pose/zone/duel/client-registry decoders, read-only `PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION` handle, `ScopedHookTransaction` and `dry_run_hook_roundtrip`. Live re-qualification is still outstanding. |
| Auto-binding intent | `docs/coordination/PROPOSED_CHANGES.md` (`PROP-MEM-AUTO-01`), `crates/maelstrom-platform/src/telemetry_oracle.rs` | Opt-in read-only reflection ladder that binds `Unbound` slots and falls back to Vision after a patch; policy and read-only handle landed, engine reflection tiers parked. |
| Degrade policy | `crates/maelstrom-core/src/conformal_drift.rs` | Auditable `CardRecheckVerdict` including `DowngradeToNeedsRecheck`. |
| Ledger/evidence substrate | `crates/maelstrom-core/src/repro_bundle.rs`, `crates/maelstrom-core/src/decision_record.rs`, `crates/maelstrom-platform/src/replay_index.rs` | SQLite-backed provenance, evidence links and hypothesis records that can replace the Python hypothesis ledger and the planned drift ledger. |
| Python tooling still present | `tools/post_patch_gate.py`, `tools/w101_update_hash_pipeline.py`, `tools/w101_build_diff.py`, `tools/w101_hypothesis_ledger.py`, `tools/w101_hook_signature_scan.py`, `tools/wizard101_hub.py`, `tools/wizdiff_adapter.py` | Offline post-patch evidence chain, structural decompile diff, hypothesis ledger, signature pre-screen and offline wizdiff/wiztype wrappers. `POST-PATCH-GATE-01` is released (6/6 tests); a real `12fe6958` run returned `ok=false` with 10 `broken` and 4 `investigating` blockers. |
| C# transitional surfaces | `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101BuildHashCheck.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101UiTreeOperation.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromCli.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs` | Hard-coded reviewed build allowlist, `SupportsClientImage`, `patch-history` command and manifest projection. Rust is canonical per `docs/RUST_MIGRATION_PROGRESS.md`. |
| Tiered response already specified | `docs/OPEN_ISSUES_REPORT_AND_PLAN_20261119.md` §R1, `docs/coordination/results/POST-PATCH-DOCTRINE-01.md`, `docs/coordination/results/W101-PATCH-HISTORY-01.md`, `docs/coordination/results/W101-BUILD-PROFILE-01.md`, `docs/coordination/CLAUDE_LIVE_RND_HANDLING_GUIDE.md` | Tier 0–3 behavior and phases P1–P6 are written. The planned tools/check_client_build.py and docs/coordination/client_builds.json do not exist. The real `12fe6958` review found a uniform +8 byte combat layout shift and produced a draft layout that was never applied. |
| Migration precedent | `crates/maelstrom-core/tests/autofill_python_parity.rs`, `docs/coordination/PROPOSED_CHANGES.md` §F.1 | Rust implementation plus differential parity against a Python oracle, then the Python oracle is retired (recorded 2026-12-02). §F.1 already scores `pelite` and `iced-x86`; no new verdict is needed to evaluate this proposal. |

No committed file is named tools/check_client_build.py or docs/coordination/client_builds.json; R1 P1–P6 remain unimplemented. No live build, process, install or test was run while preparing this proposal.

## 2. Intent

Turn the currently manual, reviewed patch procedure into a repeatable Rust-native chain:

**detect → classify → propose candidate → one review packet → reviewed promotion.**

Two distinct problems stay separate:

1. Per-launch target identity (HWND, PID, process start ticks) changes on every client start and is handled by explicit rebind (`docs/coordination/results/W101-REATTACH-147.md`), not by a hash change.
2. Per-build image SHA-256 and layout offsets change only when the binary is patched. This is the re-alignment problem. A WAD-only or equipment-data patch should stay Tier 0 and keep running; an executable rebuild with a matching hook signature is Tier 1; a rebuilt layout mismatch is Tier 2; a large structural change is Tier 3.

The chain never promotes automatically. "Convenience" means the system notices, classifies, proposes deltas and assembles the evidence a reviewer needs. A discovered offset stays a `Candidate` until the existing four-stage gate and an owner-scoped live qualification pass. Installed game files remain read-only and no network manipulation enters this path.

## 3. Bounded slices (each needs its own claim; none includes a build or live run)

**S1 — build detection and drift ledger (R1 P1 + P4).** New crates/maelstrom-platform/src/client_build.rs (control ring). Hash the installed executable and PatchInfo/LatestFileList.bin, record WAD size/mtime without bulk archive hashing, print Tier 0–3, and append source-tagged drift entries via crates/maelstrom-core/src/repro_bundle.rs and crates/maelstrom-platform/src/replay_index.rs. Reuse `client_preflight::scan_file` and `virtual_patch::sha256_hex`. Expose a read-only `client-build-status` pipe/MCP command. Zero new dependencies, zero live calls, zero allowlist writes.

**S2 — offline diff and ledger port.** New crates/maelstrom-platform/src/build_diff.rs and crates/maelstrom-core/src/hypothesis_ledger.rs (kernel-only pure state machine, no ambient I/O). Port the `matched`/`candidate`/`removed`/`added` classification of `tools/w101_build_diff.py`, the review report of `tools/w101_update_hash_pipeline.py` and the `holds`/`investigating`/`broken`/`open` status machine plus promotion blockers of `tools/w101_hypothesis_ledger.py`. Keep the Python tools as parity oracles until the differential tests pass, then retire them as with the autofill oracle.

**S3 — candidate layout patch generation.** New crates/maelstrom-w101/src/layout_candidate.rs. Consume an offline wiztype JSON type dump and the reviewed layout, emit a `CandidatePatchSet` of proposed offset deltas with per-field provenance and source digest. Only `ReviewSelection::apply_approved_to_content` may write a layout; pairing with crates/maelstrom-core/src/conformal_drift.rs and `--leaf-dry-run` keeps a degraded `NeedsRecheck` state until paired live evidence exists. This is the "diff patching" convenience, without auto-trust.

**S4 — instruction-level fingerprints (research only).** An `xtask` offline command using `iced-x86` for the instruction-level normalization currently done by hand in the 12fe6958 Ghidra scripts. Dev/research only; never linked into the production runtime. The `iced-x86` verdict and conditions are already recorded in `docs/coordination/PROPOSED_CHANGES.md` §F.1 under `PROP-MEM-AUTO-01`.

**S5 — C#/Python retirement.** After S1–S3 parity, make `games/w101/manifest.json` plus pinned fingerprint the single source of truth, reduce `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101BuildHashCheck.cs` to a thin reader or remove it, and retire the Python scanner. Removing the production `tools/w101_ui_tree.py` hook path additionally requires a supervised paired live re-qualification of `ScopedHookTransaction` and the coordinator's build slot. This is an owner-scoped live gate, not an offline code decision.

## 4. Dependency admission

S1–S3 use only dependencies already declared in `maelstrom-platform` (`serde_json`) and the workspace's pure-Rust SHA-256 in `crates/maelstrom-core/src/virtual_patch.rs`; no `Cargo.toml` edit is proposed here. `pelite 0.10.0` is only worth adding if PE version-resource extraction becomes necessary beyond the existing digest pin (`Admit with conditions`, control ring, `0/0/0/1`). `iced-x86 1.22.0` stays dev/research only (`Admit with conditions`, `1/0/0/0`). Kernel crates remain `0/0/0/0`; no new production dependency is added without a recorded 4-vector verdict inside the claiming task.

## 5. Evidence gate

The proposal is proved ready to implement, not proved working. Each implementation claim must show:

- Synthetic install folder with a WAD-only change reports Tier 0; a new executable hash with unchanged signatures reports Tier 1; a signature mismatch reports Tier 2 — all from tests, not from a live client.
- `build_diff` output matches `tools/w101_build_diff.py` on recorded decompile fixtures; ledger statuses and promotion blockers match `tools/w101_hypothesis_ledger.py` on the retained 12fe6958 ledger.
- `layout_candidate` emits a digest-bound `CandidatePatchSet` and refuses to apply without an explicit `ReviewSelection`; an unapproved delta changes no layout file.
- `python tools/check_project_board.py --allow-missing-local --strict-claims`, `python tools/check_claim_evidence.py --strict`, `python tools/check_response_format.py --strict`, `python tools/check_text_encoding.py --quiet` and `python tools/local_gate.py --staged --auto --affected` pass for the claimed paths.
- No live qualification, allowlist change, install, dependency add, game-file write or input dispatch occurs in any S1–S4 check.

## 6. Duplication

Extends `PROP-ATTACH-01`, `PROP-MEM-AUTO-01`, `PROP-ADAPTER-01`, `PROP-ONBOARD-ATTACH-01`, `PROP-AUTOFILL-RUST-01`, `PROP-REPLAY-IDX-01` and `PROP-GOV-01`; implements offline phases P1–P6 of `docs/OPEN_ISSUES_REPORT_AND_PLAN_20261119.md` in Rust rather than creating a second Python worker. Reuses released `POST-PATCH-GATE-01` and `POST-PATCH-DOCTRINE-01` and the committed evidence of `W101-PATCH-HISTORY-01`, `W101-BUILD-PROFILE-01` and `W101-REATTACH-147`. No existing `PROP-*` covers native build detection, structural diff or candidate layout promotion; no stable ID is superseded or renumbered.

## 7. Boundaries and owner-scope gates

Offline S1–S4 stay inside one claimed lane, read only local files and run short single-process tests. No build slot, second controller, hook, capture, audio, input, install, network action or game-file write is in scope. Promotion to `Verified`, allowlist edits, C# retirement rebuilds and any paired live observation stay deliberately reviewed; only owner-scoped live authorization can open those, and this proposal does not request it now. The coordinator advances the lifecycle state and owns integration.

## What this evidence does not prove

This is a proposal grounded in committed code and recorded offline results. It does not prove that a real future patch lands in the predicted tier, that file-image signatures imply loaded-image semantics, that any live memory read or dispatch is qualified, or that removing the Python/C# surfaces is safe before parity and supervised live evidence exist. No test, build or live session was run to prepare this document.
