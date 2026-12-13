# CORE-LOOK-WIRING-01 — result

Status: verified; ready for release after observed checks below.

## Deliverable

Pure `steering_error_to_relative_look_dx` converter in `leaf_executor.rs` and a `steer-relative-look` pipe command that forwards to the existing guarded relative-look dispatcher. No new dependency, no live attach.

## Checks observed

- `rustfmt --edition 2021 --check crates/maelstrom-platform/src/leaf_executor.rs crates/maelstrom-platform/src/deck_pipe_server.rs`: exit 0.
- `cargo test -p maelstrom-platform leaf`: 3 passed, 0 failed, including the new signed/clamped mouse-delta test.
- `cargo test -p maelstrom-platform adapter`: 7 passed, 0 failed, including the deck host test with `steer-relative-look` locked/unlocked cases.
- `cargo clippy -p maelstrom-platform --lib --no-deps -- -D warnings`: blocked by pre-existing lints. Three `too_many_arguments` reports point at pre-existing `leaf_executor.rs` functions whose line numbers shifted after the converter was inserted; no report targets the new converter or the new pipe arm. The remaining reports are in other platform files and were outside this claim.

## Evidence limits

Dry-run tests only. No OS input, capture, game process or live qualification. Steering remains a proposal intent until a qualified target and owner scope exist.
