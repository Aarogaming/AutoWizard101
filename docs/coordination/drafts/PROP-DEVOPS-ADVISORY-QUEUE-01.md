# PROP-DEVOPS-ADVISORY-QUEUE-01 — machine-readable devops queue and advisory delegation (proposed)

Status: **proposed**. Not an approval, a claim for implementation, a dependency add, an external-service integration or a change to the authority model. No build, install, live session, capture, input, game action, network call or devtools execution is authorized here.

Date: 2026-12-03 · author: `local-agent` · workstream: `CORE-DELIVERY` · HEAD snapshot: `43648636`.

## 1. Repository audit

| Existing file | What it provides today | Gap |
| --- | --- | --- |
| `AGENTS.md`, `WORKER_MANUAL.md`, `docs/coordination/EXTERNAL_AGENT_GUIDE.md` | Owner defines mission and non-negotiables; coordinator owns claims, board, build slot and live authorization; agents claim bounded paths, record evidence and preserve other work. | No machine-readable ready queue, capacity model or delegation record; status and priority live in prose. |
| `docs/coordination/claims.json`, `docs/coordination/workstreams.json`, `docs/GAME_WORKSTREAMS.md` | Registry of task ownership, states, workstream graph and evidence paths. | Claims are not a queue: no ready state, attempt identity, expiry warning, queue age or reviewer-seat field; updates are manual. |
| `docs/coordination/PROPOSED_CHANGES.md` | Stable proposal IDs, duplication watch, lifecycle and evidence gates. | Proposals are not ordered by an explicit eligibility predicate or capacity. |
| `docs/coordination/gemini/README.md`, `docs/coordination/gemini/QUEUE.md`, `docs/coordination/gemini/STATUS.md`, `docs/coordination/gemini/TO_GEMINI.md`, `docs/coordination/gemini/FROM_GEMINI.md` | Single-writer liaison channel, ACK / READY_FOR_REVIEW / BLOCKED, task assignments and handoffs. | Conversational handoffs dominate; reviewer capacity and stale claims are tracked by reading prose. |
| `tools/local_gate.py`, `tools/check_project_board.py`, `tools/check_claim_evidence.py`, `tools/check_response_format.py`, `tools/check_text_encoding.py`, `tools/check_glassbox.py`, `crates/xtask/src/main.rs` | Deterministic commit/board/claim/encoding/GlassBox gates. | They act at commit time, not at work selection or handoff; no advisory capacity report. |
| `crates/maelstrom-core/src/virtual_patch.rs`, `crates/maelstrom-platform/src/audit_chain.rs`, `crates/maelstrom-core/src/operation_envelope.rs` | Digest-bound candidate patches, hash-chained audit records, typed requests with pre/postconditions and idempotency. | Not used for dev-job request/attempt identity or dependency eligibility. |
| `docs/SCHEDULER_REUSE_INTEGRATION_20261110.md`, `docs/GUILD_STEWARD_LATEST_REUSE_20261110.md`, `docs/GUILD_STEWARD_SCHEDULER_REUSE_20261110.md`, `docs/AARONEOUS_MAELSTROM_REUSE_REVIEW.md` | Prior pattern-level imports: immutable pinned admission, lifecycle journal, bounded recovery, queue visibility, request/attempt separation, advisory-only capacity review. | Those imports address the **runtime** scheduler; no devops queue adopted them. Distributed claims, dependency scheduling and multi-attempt jobs were explicitly deferred. |
| `docs/coordination/results/CLAIM-EVIDENCE-REGISTRY-01.md`, `docs/coordination/results/CROSS-AGENT-EVIDENCE-RULES-01.md` | Ported evidence-check and relayed-result attribution patterns; 24h claim expiry recorded as a proposal only. | No implemented expiry warning, attempt identity or queue visibility. |
| `docs/coordination/results/CLAUDE-E2E-WIRING-AUDIT-20261203.md`, `docs/ADR_MAELSTROM_INDEPENDENT.md` | Wiring gaps such as `W101AccountScheduleRunner` with no application caller; independence boundary from Aaroneous/devtools. | Confirms that adding a third scheduler is not the fix; devtools must stay a reference, not a dependency. |
| `docs/coordination/drafts/PROP-MODEL-HANDOFF-GATES-01.md` | Deterministic gates between model handoffs, role lenses and fresh Codex qualification. | Needs a queue/capacity substrate to schedule those handoffs. |

Reference source at reviewed pin `7e7a3d3f45c3d24b8ff8de32d1e1af288840f3ed`:

| Devtools source | Implemented behavior | Boundary |
| --- | --- | --- |
| `.local/reference-repos/aaroneous-devtools/FOUNDATION_BOUNDARY.md` | Devtools is gatekeeper/policy; the product never depends on it; narrow graduation only. | Rejects onboarding it as a Maelstrom dependency or authority. |
| `.local/reference-repos/aaroneous-devtools/foundation/crates/foundation_cli/src/scheduler.rs` | Advisory capacity review: count claimed/review lanes, list ready candidates, recommend claims within capacity, report findings. | No auto-claim and no execution. |
| `.local/reference-repos/aaroneous-devtools/foundation/crates/steward/src/cards.rs` | One card per agent per tick; `implementer/reviewer/auditor/skeptic` roles and `direct/skeptic/minimal/handoff` lenses. | Advisory framing only; Maelstrom must pair it with deterministic gates. |
| `.local/reference-repos/aaroneous-devtools/foundation/crates/steward/src/verification.rs`, `.local/reference-repos/aaroneous-devtools/foundation/crates/steward/src/local_verification.rs`, `.local/reference-repos/aaroneous-devtools/foundation/crates/steward/src/job_service.rs` | Immutable request identity, exclusive claim, numbered attempts, exact result matching, explicit recovery, bounded receipt import. | Verification-job semantics, not game episodes or input ownership. |
| `.local/reference-repos/aaroneous-devtools/foundation/crates/foundation_cli/src/guild.rs`, `.local/reference-repos/aaroneous-devtools/foundation/crates/foundation_cli/src/local_worker.rs` | Log/checkpoint verification, publication ordering, bounded pending output and visible backpressure. | Its TTL takeover and automatic retry are unsuitable for desktop input. |
| `.local/reference-repos/aaroneous-devtools/contracts/guild-operation-v1.md`, `.local/reference-repos/aaroneous-devtools/governance/COORDINATION_QUEUE.md`, `.local/reference-repos/aaroneous-devtools/governance/MULTITHREAD_PROGRAM.md` | Proposed operation contract and the queue/program format the advisory scheduler reads. | The operation contract is proposed, not implemented or adopted. |

## 2. Intent

Add a **machine-readable, advisory** devops work queue and delegation view to Maelstrom's existing coordination substrate. It reports ready work, capacity, claims, review lanes, dependencies and staleness; it never assigns work, changes `docs/coordination/claims.json`, expands permissions or replaces the coordinator.

Priority means documented eligibility order, not an external scheduler's verdict. Delegation means named roles and handoff lenses, not a second controller or a new input owner. This is a devops scheduler only in the sense of work allocation; the runtime scheduler and single input owner remain exactly as `AGENTS.md` defines them.

Facts != Authority != Actions still holds: a `Ready` row is a candidate, a claim is authority to edit declared paths, and a completed gate output is evidence — none implies success or live permission.

## 3. Bounded slices

**S1 — Dev queue artifact and validator.** New coordinator-owned JSON artifact (plain name: dev-queue.json) with stable task ID, scope, status `Ready | Claimed | Review | Blocked | Done`, owner, branch, started UTC, exact owned paths, read-only inputs, dependency IDs, verification gate command, reviewer seat and a handoff record. Add a read-only validator that rejects duplicate IDs, overlapping claimed paths, missing evidence markers, undeclared writes and unknown statuses. Single writer: the coordinator. It does not edit `docs/coordination/claims.json`; it references claims by ID.

**S2 — Advisory schedule review in `xtask`.** Add a `dev-schedule-review` command to `crates/xtask/src/main.rs`: read the dev queue plus a program document, compute claimed/review lanes against configured capacity, list ready candidates, recommended claims and unassigned work, and emit a deterministic JSON report. No auto-claim, no file mutation beyond the new report, no external call. Parity-test the classification against devtools `.local/reference-repos/aaroneous-devtools/foundation/crates/foundation_cli/src/scheduler.rs` on synthetic queues; Maelstrom-specific fields stay advisory.

**S3 — Request/attempt identity for dev jobs.** Reuse `crates/maelstrom-core/src/virtual_patch.rs` digests and `crates/maelstrom-platform/src/audit_chain.rs` style records: bind a task to the exact spec/queue row hash, owned paths and gate commands; number attempts; reject conflicting replacements; keep completed evidence immutable. Distinct intended runs remain distinct episodes; do not deduplicate by identical pack or spec.

**S4 — Single dependency-eligibility predicate.** A prerequisite is satisfied only by a completed receipt with pinned artifacts and matching task identity. One predicate serves all admission paths; no branch silently skips dependency checks. Dependencies inside a game session remain with the existing module/routine graph.

**S5 — Role and lens cards with deterministic gates.** Adopt the four roles and lenses as handoff metadata, paired with `PROP-MODEL-HANDOFF-GATES-01`: spec → build/lint gate → cross-family review → independent tests → fresh qualification → evidence gate. A reviewer verdict is advisory; it cannot promote work to `Done`.

**S6 — Queue visibility and backpressure.** Read-only CLI/Studio view of queued, running, blocked and review work, age, capacity usage and unmet-prerequisite reasons. Bounded lanes only; it must never increase the number of live input owners or add polling controllers.

**S7 — Staleness warning.** Emit an advisory warning after 24 hours without an update; a successor records a handoff before taking over. No automatic reassignment, no TTL takeover and no expiry-based execution fencing.

## 4. Dependencies

S1–S7 use existing dependencies only: `crates/xtask/Cargo.toml` already has `serde_json` and `maelstrom-core`. No new CLI/TOML crate, provider SDK, service, database or network dependency is added. If a later slice needs one, it must first pass the 4-vector rubric in `docs/coordination/PROPOSED_CHANGES.md` §F.1 and be added inside a claimed task. Kernel crates remain unchanged; all new logic stays in tooling/`xtask`, never a production runtime dependency.

## 5. Evidence gate

- Validator: synthetic queues with duplicate IDs, overlapping paths, unknown status, missing evidence marker, stale claim and cross-owner edit must fail with exact reason codes; valid fixtures pass.
- Schedule review: classification matches devtools `.local/reference-repos/aaroneous-devtools/foundation/crates/foundation_cli/src/scheduler.rs` on pinned synthetic queue fixtures; capacity exceeded, unassigned work and no-ready findings are emitted; command output is JSON with a schema version. No report may claim an assignment happened.
- Attempt identity: same spec hash + attempt number is idempotent; a different body at the same attempt is `Conflict`; completed evidence survives restart; recovery records explicit abandonment.
- Dependency eligibility: a prerequisite with elapsed time but no matching receipt is not eligible; a matching pinned receipt is; no admission path bypasses the predicate.
- Handoffs: every `Done` cites exact gate commands and exit codes, reviewer seat and retained log path; no self-acceptance; `check_claim_evidence.py --strict`, `check_project_board.py --allow-missing-local --strict-claims`, response-format and encoding checks stay clean.
- Avoided changes: no `GameInputLease` TTL takeover, no automatic retry, no second scheduler registration, no external call, no devtools binary execution.

## 6. Duplication

Extends `PROP-GOV-01`, `PROP-GLASSBOX-01`, `PROP-INVARIANT-01`, `PROP-MODEL-HANDOFF-GATES-01`, `PROP-FNREQ-01` and `PROP-AUTOFILL-RUST-01`; reuses the existing Gemini channel and `docs/coordination/claims.json` rather than creating a parallel coordination channel. Prior pattern imports are recorded in `docs/SCHEDULER_REUSE_INTEGRATION_20261110.md` and the Guild/Steward reuse reviews. This proposal adds a devops queue, not a third scheduler, a second input owner or a devtools runtime dependency. No stable ID is superseded or renumbered.

## 7. Boundaries and owner-scope gates

The coordinator remains the sole writer of `docs/coordination/claims.json`, the board and the dev queue; the owner keeps mission, non-negotiable and live/irreversible authorization. Advisory recommendations never become claims by themselves. Do not adopt TTL takeover, automatic input retries, arbitrary command manifests, multiple desktop consumers, distributed claims, network transport or signatures, or the Guild DB/model/IPC stack. Do not run or install devtools programs. Any live qualification, install, external account action or dependency change needs its own owner scope.

## What this evidence does not prove

This proposal is grounded in committed documentation and read-only inspection of the pinned local devtools checkout. It does not prove that an advisory queue improves throughput, that model roles prevent blind spots, that devtools classification transfers to our workstreams, or that any gate will be honored by contributors. No build, test, devtools execution, external call, live session, capture, input or game action was run to prepare it.
