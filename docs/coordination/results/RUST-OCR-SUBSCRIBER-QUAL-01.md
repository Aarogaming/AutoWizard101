# Rust capture, OCR and subscriber qualification

Observed December 2, 2026. Scope was read-only W101 capture, one disposable OCR window, and private host replay. The fixture generator provided pixels. The Rust runner performed capture, crop, OCR, and sensor evaluation. Game input, focus changes and hooks were outside this run.

| Path | Verdict and scope |
|---|---|
| W101 to WGC to sensors | PASS for synchronization. On d0e76cd3, the 2544 by 1372 frame, sensors and exported HUD crop share sequence 1 and timestamp 554535914 ms. First frame wait was 15 ms. Cleanup verified no lease. |
| Globe location | PASS on this frame. The red and blue centers landed on their globes. Estimates were 1.000 and 0.984. The visible HUD numbers were 5144 and 514. Maximums and partially depleted globes still need independent labels before qualifying ratio accuracy. |
| OCR to both pipe response fields | PASS on the disposable window. A 600 by 220 logical window produced a 750 by 275 physical frame. Prompt was Open Harbor and quest was Find Lantern on sequence 1, timestamp 554559282 ms. Foreground was preserved. Three padded inline labels matched and a blank returned empty. On the earlier release binary, two tight positive crops returned empty. This experiment changed extent and margins together. |
| OCR on saved W101 HUD | Mixed. The Rust engine read health as 5144 and mana as “r, 514” in manually selected crops of the exact exported frame. A strict integer consumer should reject the latter. Neither W101 prompt nor quest text was established from the idle live frame. Rev4 lists both as unresolved, along with the missing energy ROI. The previously installed runner counted both empty strings as measurements. |
| Workspace knowledge to a second pipe request | PASS for valid load. Seven tables and 35 anchors matched at revision 1. FAIL on nonexistent workspace. The load returned success with zero tables and the independent readback lost the previously valid state. The handler replaces its data server before validating the candidate. |
| Rust topic distribution | Default configuration passed its one game-neutral integration test. With w101-builtin all four integration tests passed, including filtered delivery and loopback domain reads. |
| Recorded OCR to candidate ingestion and two Rust receivers | PASS for one explicit replay bridge. A private test used the disposable-window receipt to populate an adapter snapshot with the recorded prompt. Context and All received the matching observation once each. Resources received zero updates. FAIL on freshness. Resubmitting the same observation succeeded. A distinct observation one millisecond older overwrote the current prompt with stale fixture text. The combined regression exited 101. |
| Normal host to all production consumers | OPEN. At the pinned source revision evaluate-sensors returns readings to its caller, and host-tick returns the foveated report. Neither call demonstrated automatic categorized publication of those OCR readings to the scheduler, coach, HUD and recorder. Existing C# overlay, inspector and recorder paths use the C# hub. Internal W101 tree collection and its native consumer readback remain unqualified. |

## Reproduce and trace

The live runner used clean archived Rust sources at d0e76cd3 with the default features and binary SHA-256 11cc64e560d4185459285b08b77e29f57690923d3b7409984ea253e4d95a2805. The offline all-workspaces command exited 0 with skipped counts W101 1, Dodge 2, Minecraft 2. Live Observe with no HWND exited 1, and live Observe with the pinned HWND exited 0.

The second live sample used the 6a47cd84 orb detector plus candidate data-service blobs a5ceaead9e07a282e2f40ab0d0252dc5cbd351c9 (core) and 52c6290e3a30f0a44949c9c7aaa914c05b08e1c2 (platform). Both orb centers and ratios repeated. The private candidate binary SHA-256 was b827b6ba4c7480d0203739f4d881e5c718d68d132d3582f0395572390acdc406.

- Live command was maelstrom-runner --qualify-pack --slug w101 --live-observe --hwnd 1888684710. Evidence under .local/rust-flow-20261202 includes rev4-live/qualification_receipt_w101.json, rev4-live/hud_crop_w101.bmp and rev4b-live/qualification_receipt_w101.json.
- OCR and reload responses are in pinned-controls/pipe-ocr.json. The probe and nonactivating window fixture are in harness/ under the same evidence root.
- Integration command was cargo test --offline --locked -p maelstrom-platform --test categorized_data_service_tests, repeated with --features w101-builtin. The private regression is source/crates/maelstrom-platform/tests/flow_receipt_probe.rs and its output is subscriber-replay.txt.
- Source paths are crates/maelstrom-platform/src/deck_pipe_server.rs (evaluate-sensors, host-tick, data-load-workspace-knowledge), crates/maelstrom-platform/src/data_server.rs (topic distribution) and crates/maelstrom-core/src/data_service.rs (observation identity and context updates).

## Handoff for the resident runtime

1. Validate the complete candidate workspace before committing a knowledge revision. A failed reload must preserve knowledge, target identity and attached receivers. Verify a subsequent valid reload reaches existing subscribers once.
2. Scope ordering to provider, target and session epoch. Make retries idempotent and discard stale arrivals without advancing current state or notifying subscribers. Test reconnects, provider loss, frame sequence resets and independent producers.
3. Publish observations through the normal resident capture path. Carry source, target, session epoch, frame sequence, capture time, fact validity and topic. Preserve unknowns. Register the actual card scheduler, coach, recorder and HUD and collect their readbacks. Verify filters, replay/live isolation and cancellation. Use the recorded bridge as a control.
4. Keep the current C# and Python providers available during parity testing. Switch consumers individually after they agree on facts and identity across live, missing-provider, and reconnect cases.

The two tested data-service blobs subsequently landed unchanged in 4ec444bd.
