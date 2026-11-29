# CORE-PROPOSAL-REGISTER-01 — result

Snapshot HEAD: `3d143e5f` (`feat(vision): add anchor and UI-scale ROI resolution (minecraft-gui, height-ratio, fit-aspect)`). Working tree was clean before the claim was registered.

## Deliverable

`docs/coordination/PROPOSED_CHANGES.md` — running register with stable IDs, built baseline, proposal classes, duplication watch, parked/rejected rationale, and open decisions.

## Checks

- `git status --short` before the claim: empty.
- `python tools/check_project_board.py --allow-missing-local --strict-claims`: `Project board valid: 30 workstreams; evidence paths and dependency graph checked.`
- `python tools/check_claim_evidence.py --strict` before the claim: `0 warning(s), 0 new registry violation(s), 0 stale baseline entr(ies)`.
- `python tools/check_response_format.py --strict` and `python tools/check_text_encoding.py --quiet`: recorded in the final commit evidence, not in this pre-write note.

## Evidence limits

This is a documentation claim. No build, dotnet test, cargo test, Python unit test, dependency installation, capture, audio, game process, input dispatch, model inference or live qualification was performed. Every proposal in the register is explicitly unapproved until its evidence gate is met. Dependency and workstream decisions remain owner/coordinator-owned.

## Integration request

Coordinator should treat the register as input to sequencing only. Do not promote any `PROP-*` entry to an active claim without the normal claim request, evidence gate and dependency approval.
