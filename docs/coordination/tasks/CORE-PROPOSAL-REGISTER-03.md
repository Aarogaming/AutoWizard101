# CORE-PROPOSAL-REGISTER-03 — append learning and readable-state proposals

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed by local-agent under owner direction |
| Owner | local-agent |
| Mode | Documentation only; offline, no builds or live interaction |
| Depends on | `CORE-PROPOSAL-REGISTER-01`, `CORE-PROPOSAL-REGISTER-02` and the current C0 triage |

## Outcome and existing inputs

Append proposals for turning demonstrations and game knowledge into skeleton data, plus the concrete readable-state slices needed for arbitrary games: UI format/state model, control and button relevancy, menu navigation topology, and settings/preset optimization. Every new ID must name its parent epic or be marked as a distinct slice; no second learner, knowledge store or UI executor may be introduced.

Inputs inspected: `docs/coordination/PROPOSED_CHANGES.md` at HEAD `7e092e6d`, `docs/coordination/claims.json`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterRegistry.cs`, `GameAdapterSkeleton.cs`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromSessionRecorder.cs`, `crates/maelstrom-core/src/mimicry.rs`, `crates/maelstrom-core/src/adapter_manifest.rs`, `tools/game_knowledge_index.py`, `tools/game_knowledge_db.py`, `tools/game_knowledge_query.py`.

## Proposed file ownership

- `docs/coordination/tasks/CORE-PROPOSAL-REGISTER-03.md`
- `docs/coordination/PROPOSED_CHANGES.md`
- `docs/coordination/results/CORE-PROPOSAL-REGISTER-03.md`
- The claim entry for this task in `docs/coordination/claims.json`

No runtime, schema, manifest, CLI, CI or dependency file is owned here.

## Scope and non-goals

Scope: add `PROP-AUTOFILL-01`, `PROP-KNOWLEDGE-BIND-01`, `PROP-UI-STATE-01`, `PROP-AFFORDANCE-01`, `PROP-MENU-GRAPH-01`, `PROP-SETTINGS-01`; update duplication and open-decision sections; preserve the C0 consolidation map and four-wave roadmap.

Non-goals: no implementation, no new dependency approval, no build/test run, no live capture or input, no automatic promotion of learned output to `Verified`.

## Acceptance and checks

- Each entry has stable ID, layer, intent, evidence gate, duplication note and status.
- Repository audit names the existing file each slice extends.
- Self-audit records which ideas were already covered by existing epics.
- Board, claim-evidence, response-format and encoding checks pass after commit.

## Status return

Exact changed paths, checks with observed output, evidence limits, integration request, and confirmation that no processes or desktop control remain active.
