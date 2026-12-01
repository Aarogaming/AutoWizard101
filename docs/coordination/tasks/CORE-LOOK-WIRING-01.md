# CORE-LOOK-WIRING-01 — steering to guarded relative-look wiring

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed by local-agent under owner direction |
| Owner | local-agent |
| Mode | Offline Rust code + scoped tests; no live input |
| Depends on | `PROP-LOOK-01`, `PROP-ACTUATION-01` |
| Claim record | `docs/coordination/claims.json`, task_id `CORE-LOOK-WIRING-01` |

## Outcome and existing inputs

Add a pure converter from pure-pursuit heading error to relative mouse pixels and a `steer-relative-look` pipe command that forwards through the existing `actuate-relative-look` path (`CursorLockGuard`, lease, LL-hook, dry-run). No second actuator, recorder or controller is created.

Existing inputs inspected: `MaelstromNavigation/rust/core_steering.rs` (`SteeringCommand.angle_error_rad`), `crates/maelstrom-core/src/belief_state.rs` (`PhysicsConstants.px_per_deg`, default 6.5), `crates/maelstrom-platform/src/leaf_executor.rs` (`LeafIntent::RelativeLook`), `deck_pipe_server.rs` (`actuate-relative-look`).

## Proposed file ownership

- `crates/maelstrom-platform/src/leaf_executor.rs`
- `crates/maelstrom-platform/src/deck_pipe_server.rs`
- `docs/coordination/tasks/CORE-LOOK-WIRING-01.md`
- `docs/coordination/results/CORE-LOOK-WIRING-01.md`
- The claim entry for this task in `docs/coordination/claims.json`

No manifest, core, C#, CLI, CI or dependency file is owned here.

## Scope and non-goals

Scope: pure signed conversion with documented sign convention and clamping; one pipe command that reuses the guarded relative-look dispatch; offline tests.

Non-goals: no live window attach, no OS input dispatch outside dry-run tests, no new dependency, no changes to `CursorLockGuard` or `FailSafeInputActuator`, no full workspace qualification.

## Acceptance and checks

- Scoped `cargo test -p maelstrom-platform leaf` and `cargo test -p maelstrom-platform adapter` pass.
- `rustfmt --edition 2021 --check` on owned Rust files passes.
- Staged local gate passes.
- Negative cases reject non-finite error, invalid gain/step and unlocked pointer state.

## Status return

Exact changed paths, checks with observed output, evidence limits, integration request, and confirmation that no processes or desktop control remain active.
