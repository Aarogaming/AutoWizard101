# CORE-PROPOSAL-REGISTER-01 — running proposal register for Maelstrom

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed by local-agent under owner direction |
| Owner | local-agent |
| Mode | Documentation only; offline, no builds or live interaction |
| Depends on | None |
| Claim record | `docs/coordination/claims.json`, task_id `CORE-PROPOSAL-REGISTER-01` |

Read the root `AGENTS.md` and `docs/coordination/EXTERNAL_AGENT_GUIDE.md` before editing this file or the register.

## Outcome and existing inputs

Produce `docs/coordination/PROPOSED_CHANGES.md`: one stable-ID register of proposed Maelstrom changes, each audited against the committed implementation at a stated HEAD, and audited against the other proposals for duplication. Record the audit evidence in `docs/coordination/results/CORE-PROPOSAL-REGISTER-01.md`.

Existing inputs inspected before writing: `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs`, `GameAdapterManifest.cs`, `JobDeckHost.cs`, `IGameAdapter.cs`, `MaelstromNavigation/src/steering.rs`, `MaelstromNavigation/rust/core_steering.rs`, `crates/maelstrom-core/src/adapter_manifest.rs`, `crates/maelstrom-core/src/mimicry.rs`, `tools/adapter_manifest.py`, `tools/replay_scorecard.py` (isolated branch), `games/minecraft/*`, `docs/PRODUCT.md`, `docs/DESKTOP_GAME_PLAYER_PLAN.md`, `docs/architecture/LANGUAGE_ALLOCATION_AND_WORKFLOWS.md`.

## Proposed file ownership

- `docs/coordination/tasks/CORE-PROPOSAL-REGISTER-01.md`
- `docs/coordination/PROPOSED_CHANGES.md`
- `docs/coordination/results/CORE-PROPOSAL-REGISTER-01.md`
- The claim entry for this task in `docs/coordination/claims.json`

Everything else is read-only. Do not edit runtime code, `Cargo.toml`, host/CLI files, or other agents' claims.

## Scope and non-goals

Scope: documentation, stable proposal IDs, built-versus-proposed classification, duplication matrix, parked/rejected rationale, and open owner decisions. Each proposal records the layer it touches, the exact existing file it extends, the evidence required before it can be admitted, and any new dependency requiring approval.

Non-goals: no implementation, no dependency installation, no build or test run, no live process access, no input dispatch, no capture or audio, no model work, no CI or gate changes, no promotion of any proposal to authority.

## Acceptance and checks

- The register names a HEAD snapshot and states that entries are proposals, not approvals.
- Every proposal has a unique ID, layer, built/proposed status, evidence gate, and duplication links.
- Repository audit and self-audit are separate sections.
- `python tools/check_project_board.py --allow-missing-local --strict-claims` passes.
- `python tools/check_claim_evidence.py --strict` passes after the owned paths are committed.
- `python tools/check_response_format.py --strict` and `python tools/check_text_encoding.py --quiet` pass.
- No build, live, dependency or desktop action is reported.

## Status return

Exact changed paths, checks run with observed results, evidence limits, integration requests, and confirmation that no processes or desktop control remain active. Central status updates remain coordinator-owned.
