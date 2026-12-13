# CORE-ADAPTER-QUAL-01 — Rust adapter qualification gates

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed by local-agent under owner direction |
| Owner | local-agent |
| Mode | Offline Rust code + scoped tests; no live attach or capture |
| Depends on | `PROP-ATTACH-01`, `PROP-FACTS-01`, `PROP-KEYMAP-01` |
| Claim record | `docs/coordination/claims.json`, task_id `CORE-ADAPTER-QUAL-01` |

## Outcome and existing inputs

Add Rust ROI scale resolution to `crates/maelstrom-platform/src/adapter_sensors.rs` so `hud-calib.json` entries using `minecraft-gui`, `height-ratio` and `fit-aspect` resolve to pixel rects without C# `MaelstromDesktopSensors`. Wire the resolver into the existing `adapter-test-sensor` / `evaluate-sensors` pipe command when an explicit `hud_calib` JSON document is supplied.

Already present and verified, therefore not reimplemented: `AdapterManifest::validate_live_qualification_ready` (rejects `"auto"` fingerprint), `detect_3d_action_keymap_anomalies` (Sprint/Sneak inversion and missing `TurnCamera`), and WGC frame fallback in the `evaluate-sensors` pipe arm.

## Proposed file ownership

- `crates/maelstrom-platform/src/adapter_sensors.rs`
- `crates/maelstrom-platform/src/deck_pipe_server.rs`
- `docs/coordination/tasks/CORE-ADAPTER-QUAL-01.md`
- `docs/coordination/results/CORE-ADAPTER-QUAL-01.md`
- The claim entry for this task in `docs/coordination/claims.json`

No manifest, core, CLI, CI or C# file is owned here. `games/minecraft/manifest.json` stays at `"auto"` until the owner supplies a real build fingerprint; no value is fabricated.

## Scope and non-goals

Scope: pure scale math, anchored rect resolution, hud-calib JSON parsing, optional pipe argument, offline unit tests.

Non-goals: no live window attach, no WGC capture run, no input dispatch, no fingerprint fabrication, no C# changes, no new dependency, no full workspace build.

## Acceptance and checks

- Scoped `cargo test -p maelstrom-platform adapter` passes.
- `cargo fmt --check` for owned Rust files; clippy if available and bounded.
- Local gate on the staged files passes.
- Negative tests reject unknown anchors, zero/overflow dimensions and invalid calibration entries.

## Status return

Exact changed paths, checks with observed output, evidence limits, integration request, and confirmation that no processes or desktop control remain active.
