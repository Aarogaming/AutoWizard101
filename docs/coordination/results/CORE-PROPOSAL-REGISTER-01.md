# CORE-PROPOSAL-REGISTER-01 — result

Snapshot HEAD: `3d143e5f` (`feat(vision): add anchor and UI-scale ROI resolution (minecraft-gui, height-ratio, fit-aspect)`). Working tree was clean before the claim was registered.

## Deliverable

`docs/coordination/PROPOSED_CHANGES.md` — running register with stable IDs, built baseline, proposal classes, duplication watch, parked/rejected rationale, and open decisions.

## Checks

- `git status --short` before the claim: empty.
- Pre-claim: `python tools/check_project_board.py --allow-missing-local --strict-claims` returned `Project board valid: 30 workstreams; evidence paths and dependency graph checked.`; `python tools/check_claim_evidence.py --strict` returned `0 warning(s), 0 new registry violation(s), 0 stale baseline entr(ies)`.
- Staged gate before commit: `python tools/local_gate.py --staged --auto --affected` passed board, claims, response and encoding checks; first attempt failed only because the release note lacked an evidence marker, which was corrected before the passing run.
- Commit `8e4939a6` carries `Local-Gate: passed (board, claims, response, encoding; affected; tree 27d1a84d5db8)`.
- Post-commit: board valid; claim evidence `0 warning(s), 0 new registry violation(s), 0 stale baseline entr(ies)`; response format `2 marked file(s), 0 warning(s)`; text encoding `0 violation(s), 0 excluded file(s)`. `git status --short` empty.

## Evidence limits

This is a documentation claim. No build, dotnet test, cargo test, Python unit test, dependency installation, capture, audio, game process, input dispatch, model inference or live qualification was performed. Every proposal in the register is explicitly unapproved until its evidence gate is met. Dependency and workstream decisions remain owner/coordinator-owned.

## Integration request

Coordinator should treat the register as input to sequencing only. Do not promote any `PROP-*` entry to an active claim without the normal claim request, evidence gate and dependency approval.
