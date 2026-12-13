# Shrink-only claim evidence baseline

Run `python tools/check_claim_evidence.py --strict --baseline-ref HEAD` before
integrating local changes. The gate checks released-claim evidence and dirty
path ownership, rejects entries that no longer mask a violation, and rejects
any entry absent from the reference revision. A missing reference or baseline
blob fails closed. The advisory report checks still become mandatory in strict
mode.

The existing CI definition uses the pull request base or previous push
revision. Manually dispatched runs and branch-creation events use the first
parent. The Python job checks out history for that comparison. The GitHub
workflow has yet to run remotely.

The scheduler file is covered by active claim `CAPTURE-RESPONSE-PIPELINE-01`.
The coordinator released `CLAIM-EVIDENCE-REGISTRY-01`,
`MCP-CAPABILITY-CLASSES-01`, and `CROSS-AGENT-EVIDENCE-RULES-01` with their
recorded commits. Backfill reduced the baseline from 297 to 87 entries. The
210 resolved claims each have a Git commit and an exact report path in their
release note. These citations establish where the evidence was archived.
They do not re-qualify reported live observations.

The 87 remaining entries need individual review because the claim has another
defect or lacks an unambiguous archived report matching its task ID.
The strict revision check and all 21 checker tests passed locally.
