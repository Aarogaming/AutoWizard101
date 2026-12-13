# CORE-ONBOARD-PROPOSAL-01 — result

Documentation-only claim. No build, window attach, capture, input or live qualification.

## Observed gap

`--run-host --slug --hwnd` and the named-pipe commands provide attach primitives, and `record-session` exists in the C# CLI, but there is no single Rust-native onboard/train/demonstrate command that discovers a target, pins identity, selects a pack, opens capture, records a synchronized demo and emits Candidate skeleton entries.

## Deliverable

`PROP-ONBOARD-ATTACH-01` and `PROP-DEMO-TRACE-BRIDGE-01` appended to `docs/coordination/PROPOSED_CHANGES.md` with duplication links and open decisions. These are proposals, not approvals.
