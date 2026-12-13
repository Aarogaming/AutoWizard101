# Proposed cross-repository development orchestration

Status: proposal for Devtools review. Scope: repository operations.

Aaroneous Devtools coordinates work across repositories. Each repository owns its engineering decisions, changes and evidence. Maelstrom owns the live controller and qualification verdict. Aaroneous can adopt shared evidence contracts after independent use in two workspaces demonstrates that they retain their meaning.

## Existing pieces

Devtools already defines read-only workspace cards in contracts/workspace-cards/v1.md. Maelstrom RepoOps reads the reviewed pipeline and reserves one live slot transactionally. The resident host separately enforces input ownership. A Codex heartbeat polls for work. The pinned preflight pilot routed evidence for 4a74a922 through Devtools; OpenCode returned an independent evidence review after manual dispatch. Preserve the raw reviewer output alongside the corrected case counts. Review of a receipt and execution of a test are different events.

## Proposed handoff

Gemini drafts; Claude grounds and tests the pinned revision; Codex claims and qualifies it; Gemini receives the verdict and proposed repairs. OpenCode can independently review saved evidence. Bind each handoff to the workspace, work item, stage, role, source revision, candidate digest, acceptance criteria, dependencies, resource slot, prior receipt and superseded finding. Record the provider and model actually used. Preserve earlier verdicts when a repair changes the outcome.

Extend the Devtools workspace-card contract and reuse each repository's queue adapter. Dependency order determines readiness. Each scarce resource has its own reservation; nested work decomposes into child items. A stuck desktop job should leave independent reviews runnable. Persist claim and completion before acknowledging delivery. Duplicate notices, stale revisions and worker restarts must preserve ownership. Event notifications can wake workers; polling reconciles missed notifications. Keep scheduling and repository locks out of the game runtime.

## First acceptance test

Route a pinned Maelstrom regression and an unrelated Aaroneous evidence card through the same Devtools scheduler. Hold the Maelstrom desktop slot and verify that the Aaroneous review advances. Deliver a duplicate event and restart a worker. Verify one claim per exclusive slot, one accepted receipt per revision, explicit supersession and no automatic desktop takeover. Replay the resulting evidence references back into both repositories. Only then promote the common evidence fields into Aaroneous. Automatic dispatch, event wakes, and this two-workspace recovery test remain proposed.