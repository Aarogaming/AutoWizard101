# CORE-ADAPTER-QUAL-01 — result

Status: verified and committed under this claim. One test failure was found and fixed before release; see checks below.

## GlassBox commentation applied

- `adapter_sensors.rs` module header now states ownership, boundaries, spec ids and fail-closed behavior.
- `SensorRoiRect` and `SensorFactValue` document preconditions and the first-class `Unknown` result.
- Bar-gauge luma/chroma cutoffs are documented as heuristic defaults requiring replay tuning, not a qualified detector.
- `HudRoiSpec`, scale defaults, `resolve_hud_scale`, `resolve_hud_roi` and `parse_hud_calib_rois` document ownership, rationale for 320x240/1..4 and 1280x720, preconditions, postconditions and fail-closed errors.
- `sensor_rois_from_request` in `deck_pipe_server.rs` documents ownership, precedence, and that malformed calibration fails closed.
- No `unsafe` blocks were added by this claim; no safety/lease/hook path was modified.

## Deliverable

Rust-native hud-calib ROI resolution for adapter sensors, plus pipe wiring for an explicit `hud_calib` JSON argument. Existing fingerprint and keymap gates are left unchanged because they already fail closed.

## Checks observed

- `rustfmt --edition 2021 --check crates/maelstrom-platform/src/adapter_sensors.rs crates/maelstrom-platform/src/deck_pipe_server.rs`: exit 0 after formatting both files.
- `cargo test -p maelstrom-platform adapter`: first run 6 passed / 1 failed (`parses_hud_calib_json_into_pixel_rois` expected `hud.hearts` but calibration keys were unprefixed). Fixed by emitting `hud.<entry>` ROI keys to match `provides_data.roi_key`; second run `7 passed; 0 failed`, plus the other filtered binaries passed.
- `cargo clippy -p maelstrom-platform --lib --no-deps -- -D warnings`: **could not pass**. 18 pre-existing lints were reported in `client_preflight.rs`, `input_lease.rs`, `leaf_executor.rs`, `operation_scheduler.rs`, `overlay_renderer.rs`, `overlay_window.rs`, `platform_runner.rs`, `safe_input_actuator.rs` and `tray_host.rs`; none were in the two files owned by this claim. Those files are outside this claim and were not edited.
- `cargo clippy -p maelstrom-platform --lib -- -D warnings` also failed earlier on 15 pre-existing lints in `maelstrom-core` (`maelstrom_vm.rs`, `mimicry.rs`, `primitives.rs`, `state_hash.rs`).

## Evidence limits

No live attach, capture, input, install or gameplay. No build fingerprint was fabricated; `games/minecraft/manifest.json` remains unpinned until the owner supplies a real digest. Scoped Rust tests only; no full workspace qualification is claimed.
