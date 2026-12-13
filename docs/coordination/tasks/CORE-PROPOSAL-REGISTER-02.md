# CORE-PROPOSAL-REGISTER-02 — append post-review proposals to the register

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed by local-agent under owner direction |
| Owner | local-agent |
| Mode | Documentation only; offline, no builds or live interaction |
| Depends on | `CORE-PROPOSAL-REGISTER-01` register and the current C0 triage |

## Outcome and existing inputs

Append the proposals that came out of the later design reviews but were absent from the current 67-ID register: `PROP-FNREQ-01` (typed function requests), `PROP-CALLOUT-01` (typed callout bus), and `PROP-SKILLREG-01` (skill resolver registry). Re-check previously reviewed suggestions against the register before adding anything; record already-covered items as covered rather than re-adding them. Preserve the other lane's C0 consolidation map and four-wave roadmap.

Inputs inspected: `docs/coordination/PROPOSED_CHANGES.md` at HEAD `1eb2e347`, `docs/coordination/claims.json`, `ProjectMaelstrom/ProjectMaelstrom/Utilities/GameAdapterSkeleton.cs`, `IGameActionProvider.cs`, `JobDeck.cs`, `MaelstromCapabilityRouter.cs`, `DesktopInputActuator.cs`, `games/minecraft/*`.

## Proposed file ownership

- `docs/coordination/tasks/CORE-PROPOSAL-REGISTER-02.md`
- `docs/coordination/PROPOSED_CHANGES.md`
- `docs/coordination/results/CORE-PROPOSAL-REGISTER-02.md`
- The claim entry for this task in `docs/coordination/claims.json`

No runtime, schema, manifest, CLI, CI or dependency file is owned here.

## Scope and non-goals

Scope: register edits only — new proposal entries, duplication-table rows, parked/rejected note, open-decision note, and a header amendment identifying the second snapshot. Explicitly mark `PROP-SKILLREG-01` as a duplicate of `PROP-FACTS-01` rather than creating a second epic. Link `PROP-CALLOUT-01` to the existing watchdog/VLM and message-bus entries.

Non-goals: no implementation, no dependency approval, no build/test run, no live input or capture, no changes to another agent's consolidation decisions.

## Acceptance and checks

- Every added entry has a stable ID, layer, intent, evidence gate, duplication note and status.
- Self-audit states which reviewed suggestions were already covered and therefore not re-added.
- Board, claim-evidence, response-format and encoding checks pass after commit.
- No build, dependency or live action is reported.

## Status return

Exact changed paths, checks with observed output, evidence limits, integration request, and confirmation that no processes or desktop control remain active.
