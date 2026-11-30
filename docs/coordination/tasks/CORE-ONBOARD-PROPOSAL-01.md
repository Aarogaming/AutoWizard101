# CORE-ONBOARD-PROPOSAL-01 — universal attach/onboard proposals

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed by local-agent under owner direction |
| Owner | local-agent |
| Mode | Documentation only; no build, code or live attach |
| Depends on | `PROP-ATTACH-01`, `PROP-UX-ONBOARD-01`, `PROP-DISTILL-01`, `PROP-AUTOFILL-RUST-01` |
| Claim record | `docs/coordination/claims.json`, task_id `CORE-ONBOARD-PROPOSAL-01` |

## Outcome and existing inputs

Append `PROP-ONBOARD-ATTACH-01` (one attach descriptor and command chain) and `PROP-DEMO-TRACE-BRIDGE-01` (one demo interchange format between C# recording and Rust `GenericDemonstrationTrace`) to `docs/coordination/PROPOSED_CHANGES.md`, with duplication links and open decisions.

Inputs inspected: `crates/maelstrom-platform/src/runner_main.rs` (`--run-host --slug --hwnd`, `--serve-pipe`), `deck_pipe_server.rs` (`adapter-select`, `connect`, `capture-open`, `preflight-window`, `adapter-validate`, `evaluate-sensors`, `host-tick`), `ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromCli.cs:556-572` (`record-session`), `crates/maelstrom-core/src/mimicry.rs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromSessionRecorder.cs`, `tools/skeleton_autofill.py`.

## Proposed file ownership

- `docs/coordination/PROPOSED_CHANGES.md`
- `docs/coordination/tasks/CORE-ONBOARD-PROPOSAL-01.md`
- `docs/coordination/results/CORE-ONBOARD-PROPOSAL-01.md`
- The claim entry for this task in `docs/coordination/claims.json`

No code, manifest, CLI, CI or dependency file is owned here. The unverified adapter-qualification Rust files remain outside this claim.

## Scope and non-goals

Scope: documentation entries only. Include the observed gap (no single onboard command), the proposed descriptor/command chain, trace-bridge contract, and duplication links to existing epics.

Non-goals: no implementation, no build, no live window attach, no input dispatch, no promotion of proposals to approved work.

## Acceptance and checks

- Each new entry has stable ID, layer, intent, evidence gate, duplication note and status.
- Board, claim-evidence, response-format and encoding checks pass after commit.
- No build or live action is reported.

## Status return

Exact changed paths, checks with observed output, evidence limits, integration request, and confirmation that no processes or desktop control remain active.
