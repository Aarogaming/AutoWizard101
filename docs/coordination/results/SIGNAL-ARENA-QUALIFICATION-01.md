# Signal Arena pixel-to-subscriber qualification

CORE-DELIVERY / SIGNAL-ARENA-QUALIFICATION-01. Offline fixture harness. Partial pass. Source checkout observed at 7ea39a4d; example binary SHA-256 A50CA0AD28C8035D5096F456A76312AFE3C70422F8C26C550E2E07F17CABF95A.

The producer receives 1500×900 BGRA pixels. It finds light connected card faces, runs the platform WinRT OCR adapter, normalizes the first word against the six declared titles and publishes one replay-scoped Context observation through MaelstromDataServer. An independent scorer reads the seed and engine state after delivery. It compares the actual subscriber payload by slot and title. No DOM access in the reader, no seed or oracle hand passed to Rust. The observer uses an in-process subscriber and an isolated server instance. This is an example, not an installed resident-host command.

## Frozen holdout

Eight unseen seeds (17, 79, 83, 241, 361, 419, 853, 1601) rendered at three real browser UI zoom settings. An earlier pair of seeds exposed small-text failures and was excluded from the frozen results.

| Scale | Correct titles | Exact hands | Request to subscriber output p95 | Rust ingress to subscriber p95 |
| --- | ---: | ---: | ---: | ---: |
| 65% | 53/56 | 5/8 | 778 ms | 183 ms |
| 100% | 56/56 | 8/8 | 609 ms | 126 ms |
| 135% | 56/56 | 8/8 | 652 ms | 132 ms |

Surge 12/12, Screen 36/36, Spark 33/33, Focus 45/45, Flare 15/18, Mend 24/24. All three misses returned unknown for small Flare titles; raw OCR printed an internal em dash in place of a letter. Zero wrong known titles. Blank-frame negative only; unfamiliar-card false-positive rate unqualified. No tuning against this frozen result.

Cold timing starts before headless browser launch and ends on receipt of the observer stdout line. Includes screenshot encoding, disk interchange, pixel conversion and Rust process launch. Rust ingress begins after raw file read and ends at subscriber receipt. Eight observations per scale; exploratory p95. The test does not measure Windows game-window attachment, steady-state OS capture, or account/session handshake.

Separate persistent run used thirty archived screenshots followed by a blank. Thirty-one consecutive revisions each delivered exactly one notification to the registered subscriber. All nonblank frames contained slots 1–7 exactly once. Blank frame delivered an empty hand. No retry-after-crash or transport-level exactly-once guarantee tested.

## Reproduction and evidence

From the checkout build with cargo build --offline -p maelstrom-platform --example signal_arena_qualification. Run signal_arena_qualification.exe followed by ordered BGRA frame paths. The dimensions are fixed for this qualification. Compare each output line against the separate scorer. rustfmt --edition 2021 --check passed.

Evidence directory: C:/Users/aarog/.codex/visualizations/2026/10/30/01a18afe-7c09-7500-af76-c80a05ab85de. Fixtures and drivers: signal-arena.html, signal-arena-render.html, arena-frozen.py, arena-frozen-score.cjs, arena-frozen-scored.json, arena-persistent.jsonl. Browser and simulator render inputs; Python/OpenCV decodes PNG to BGRA; JavaScript scores. Rust owns segmentation, OCR, publication, subscription and readback. Private truth is excluded by process inputs, not by an OS security boundary.

Next: qualify a dedicated title crop at small font sizes, add unfamiliar titles, test a resident capture owner and repeated frame IDs, then measure a warm interactive process attach and capture path independently. No promotion to Verified.
Focused Clippy deferred: it waited behind a separate Cargo build in the shared target. Only the waiting Signal Arena invocation was stopped. Full gate and commit pending coordinator review.

## Persistent trainer window qualification, 2026-12-04

PASS, bounded offline trainer. Base b7b0a5c0 plus the claimed example changes. Debug executable SHA-256 D5C5F38BDB9CBB2BF4F802F4FAF2B61408A4B158C38319F2628A281307D5B589. Built with cargo build --offline -p maelstrom-platform --example signal_arena_qualification. The example links the platform WgcWindowCapturer and receives Context snapshots through a MaelstromDataServer topic subscription in the same process.

One trainer HWND, one capture owner, nine changing deals. The driver verified the unique window title and browser PID and checked the deal epoch before and after each observation. The observer received only the handle, count, and newline readiness signals. The scorer used private seeds 269,271,277,281,283,293,307,311,313 with repeating zooms 65%,100%,135%. Exactly nine subscriber messages and seven correctly labeled slots per message. No extra queued delivery per publication. Two fresh 65% Flare instances passed. Attach request to first usable BGRA frame 343.675 ms, frame availability to first received hand 161.766 ms, total 505.441 ms. Subsequent eight frame-available-to-receive samples 143.322–181.410 ms. These exclude renderer-to-frame latency. Duplicate producer submissions, process restart and cross-process delivery semantics are separate gates.

The initial nine-deal cold reattach run missed six title reads at 65%. Corrected Unicode character substitution and added a second OCR scale on an unresolved first pass. Archived 65% regression reads 70/70 slots, including seven Flare instances. Blank image produced zero slots. Fifty-plus samples per scale and unfamiliar titles remain useful before a tail-latency or generalization claim. Full gate and commit pending coordinator checkpoint.

Receipts and reproduction drivers in the evidence directory above: arena-window-run.py, arena-wgc-rows.json, arena-persistent-run.py, arena-persistent-rows.json, arena-wgc-score.cjs, arena-regression-score-input.json and arena-regression-deliveries.jsonl. Score with node arena-wgc-score.cjs arena-persistent-rows.json. The fixture opened and closed its own browser window. No game attachment.
