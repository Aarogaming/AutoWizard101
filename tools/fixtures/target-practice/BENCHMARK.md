# Target Practice, December 2

Rust reflex connected-region detection on screenshot pixels selects a unique amber shape. Maelstrom core projects the center into a ClickAt action. A disposable headless Edge adapter captures the canvas and dispatches pointer down/up to that page. Python transports pixels and actions. No target coordinates, shape IDs, deadlines or seed enter the policy. Debug Rust build. Each random session records an OS-generated seed for replay.

Run from the repository root with `cargo build --offline --locked -p maelstrom-reflex --example target_practice`, then `python tools/fixtures/target-practice/benchmark.py` and repeat with `--rounds 160`. Dependencies for the benchmark are local Edge, Pillow and websockets. The fixture itself only needs a browser.

Each cell reports center hits / trials, mean center error in logical pixels, and nearest-rank p95 reaction time in milliseconds. Both timing and error include every trial with a pointer event, including misses. Expirations without clicks count against hit rate and have no reaction time or error. Timing starts at the fixture animation callback and ends at pointer-down. At five trials p95 is the sample maximum.

## 75 trials per seed

Raw local receipt `.local/target-practice/1796237924799343400.json`, SHA-256 `43f0905f4805ea14915b583a5edd64eec3c93a4f528f6d9323388f81cfc7b215`.

| Deadline ms | 1 | 3438592386 | 1332043575 |
|---:|---|---|---|
| 1800 | 5/5, 0.00 px, 273.4 ms | 5/5, 0.00 px, 65.0 ms | 5/5, 0.00 px, 49.8 ms |
| 1494 | 5/5, 0.00 px, 113.8 ms | 5/5, 0.00 px, 63.9 ms | 5/5, 0.00 px, 49.6 ms |
| 1240 | 5/5, 0.00 px, 62.8 ms | 5/5, 0.00 px, 49.8 ms | 5/5, 0.00 px, 41.6 ms |
| 1029 | 5/5, 0.00 px, 50.0 ms | 5/5, 0.00 px, 50.9 ms | 5/5, 0.20 px, 41.2 ms |
| 854 | 5/5, 0.00 px, 51.6 ms | 5/5, 0.00 px, 53.8 ms | 5/5, 0.00 px, 41.7 ms |
| 709 | 5/5, 0.00 px, 53.0 ms | 5/5, 0.00 px, 50.5 ms | 5/5, 0.00 px, 47.4 ms |
| 588 | 5/5, 0.00 px, 60.4 ms | 5/5, 0.00 px, 49.7 ms | 5/5, 0.00 px, 47.4 ms |
| 488 | 5/5, 0.00 px, 63.1 ms | 5/5, 0.00 px, 50.3 ms | 5/5, 0.00 px, 48.0 ms |
| 405 | 5/5, 0.00 px, 51.7 ms | 5/5, 0.00 px, 50.5 ms | 5/5, 0.20 px, 46.8 ms |
| 336 | 30/30, 0.00 px, 57.3 ms | 30/30, 0.07 px, 50.1 ms | 30/30, 0.00 px, 45.5 ms |

- Seed 1: all center hits.
- Seed 3438592386: all center hits.
- Seed 1332043575: all center hits.

## 160 trials per seed

Raw local receipt `.local/target-practice/1796237964030048800.json`, SHA-256 `08e88e00579752cad8c4561b166282bb4c1c2a046562aab72c04a102f7248703`.

| Deadline ms | 1 | 3456380517 | 1770207174 |
|---:|---|---|---|
| 1800 | 5/5, 0.00 px, 244.5 ms | 5/5, 0.00 px, 46.6 ms | 5/5, 0.00 px, 45.7 ms |
| 1494 | 5/5, 0.00 px, 42.7 ms | 5/5, 0.00 px, 44.8 ms | 5/5, 0.40 px, 42.3 ms |
| 1240 | 5/5, 0.20 px, 40.1 ms | 5/5, 0.00 px, 45.0 ms | 5/5, 0.00 px, 46.8 ms |
| 1029 | 5/5, 0.00 px, 40.5 ms | 5/5, 0.20 px, 40.2 ms | 5/5, 0.00 px, 41.0 ms |
| 854 | 5/5, 0.00 px, 47.8 ms | 5/5, 0.00 px, 45.8 ms | 5/5, 0.00 px, 41.7 ms |
| 709 | 5/5, 0.00 px, 45.2 ms | 5/5, 0.00 px, 42.5 ms | 5/5, 0.00 px, 45.6 ms |
| 588 | 5/5, 0.00 px, 41.0 ms | 5/5, 0.00 px, 47.1 ms | 5/5, 0.00 px, 45.5 ms |
| 488 | 5/5, 0.00 px, 44.6 ms | 5/5, 0.20 px, 46.3 ms | 5/5, 0.00 px, 40.9 ms |
| 405 | 5/5, 0.00 px, 45.1 ms | 5/5, 0.00 px, 41.5 ms | 5/5, 0.00 px, 40.1 ms |
| 336 | 5/5, 0.00 px, 45.2 ms | 5/5, 0.00 px, 46.9 ms | 5/5, 0.00 px, 40.7 ms |
| 279 | 5/5, 0.00 px, 45.8 ms | 5/5, 0.00 px, 41.0 ms | 5/5, 0.00 px, 45.2 ms |
| 232 | 5/5, 0.00 px, 41.8 ms | 5/5, 0.00 px, 40.2 ms | 5/5, 0.00 px, 45.8 ms |
| 192 | 5/5, 0.00 px, 41.8 ms | 5/5, 0.00 px, 39.8 ms | 5/5, 0.00 px, 41.6 ms |
| 160 | 5/5, 0.00 px, 41.0 ms | 5/5, 0.40 px, 40.0 ms | 5/5, 0.00 px, 47.4 ms |
| 133 | 5/5, 0.00 px, 47.4 ms | 5/5, 0.00 px, 41.7 ms | 5/5, 0.00 px, 46.1 ms |
| 110 | 5/5, 0.00 px, 45.5 ms | 5/5, 0.20 px, 45.4 ms | 5/5, 0.00 px, 40.4 ms |
| 91 | 5/5, 0.00 px, 49.0 ms | 5/5, 0.00 px, 46.4 ms | 5/5, 0.00 px, 46.8 ms |
| 76 | 5/5, 0.00 px, 41.3 ms | 5/5, 0.00 px, 44.7 ms | 5/5, 0.00 px, 45.9 ms |
| 63 | 5/5, 0.00 px, 40.8 ms | 5/5, 0.00 px, 47.3 ms | 5/5, 0.00 px, 41.5 ms |
| 52 | 14/15, 18.42 px, 45.6 ms | 10/10, 0.10 px, 45.6 ms | 10/10, 0.00 px, 41.7 ms |
| 43 | 20/30, 44.26 px, 42.5 ms | 25/35, 42.92 px, 44.0 ms | 25/35, 55.87 px, 42.0 ms |
| 36 | 0/20, 303.55 px, 37.7 ms | 0/20, 272.32 px, 38.9 ms | 0/20, 266.26 px, 8.0 ms |

- Seed 1: first failure on trial 106, 36 ms (expired).
- Seed 3456380517: first failure on trial 102, 43 ms (expired).
- Seed 1770207174: first failure on trial 106, 36 ms (expired).

Only solid-shape aiming was qualified. The local crop picker accepts labeled PNG/JPEG button crops for placement drills. X and Continue recognition on held-out gameplay captures remains unmeasured.

## Source-frame audit and recorded-button replay

A 24-bit strip on each painted frame encodes paint sequence and trial ordinal. The browser adapter decodes it for the receipt and masks the top four rows before sending pixels to Rust. Aim records include capture sequence, painted frame, trial and click coordinates. Pointer-down records independently include the currently painted frame and active trial. Join sent aims to pointer-downs in order; the runner checks the counts. The guarded adapter samples the live canvas at the proposed point immediately before dispatch and reacquires a frame if the amber target pixel has disappeared. A target can still change between the sample and delivery.

| Seed | Center hits / 160 before, after | Aimed at immediately previous target before, after | Stale proposals suppressed |
|---|---|---|---|
| 1 | 125, 126 | 16, 2 | 25 |
| 3456380517 | 127, 130 | 16, 1 | 21 |
| 1770207174 | 127, 129 | 15, 0 | 28 |

All 47 unchecked and three guarded one-trial-late clicks fell within the center tolerance of the source trial. Total center hits rose from 379 to 385 across 480 trials per condition. Rejection prevents a misplaced click but does not guarantee enough time remains for a replacement click. These single paired runs use the same seeds and adaptive policy; different outcomes can change the time budgets assigned later.

Reproduce with `python tools/fixtures/target-practice/benchmark.py --rounds 160 --seeds 1 3456380517 1770207174` and repeat with `--unchecked`. Source receipts:

- `.local/target-practice/1796238571284147700.json` SHA-256 `4d03e67a0ddf44e7e8ba705f4c5e32421e08578bf6679e3febe6dbea7b42dd66`
- `.local/target-practice/1796238593810246800.json` SHA-256 `d075dd7591c6b96830bcb8a2d89bbb1856358229eb0189d922c651b95714c472`

### Actual Windows OCR with recorded game artwork

`ClicksRecordedButtonsAndIndependentRunFromLivePixels` painted both recorded controls simultaneously on a disposable WinForms window, exchanged their positions on holdout, captured the HWND client pixels, attempted Windows OCR first and supplied the reference-run crop for template fallback. The fixture received each click and independently checked its location. The W101 game itself was never targeted.

| Recording source | Continue | X |
|---|---|---|
| Reference: November 21 Diego OCR crop and November 24 wizard sheet | Template at (114,147); OCR missed | Template at (297,59); OCR missed |
| Holdout: November 22 Diego frame 265 and November 27 full wizard sheet | Windows OCR at (323,55) | Reference template at (53,146); OCR missed |

Run the opt-in Release test with `MAELSTROM_RECORDING_ROOT` set to the local archive directory. One test passed with four verified fixture clicks. This qualifies the two crop pairs on a live desktop UI. Full-scene distractors, other render scales and live gameplay clicks require separate evidence.

## Full recorded scenes, December 2

The per-monitor-aware disposable window painted the complete held-out Diego frame (2544 x 1372, November 22) and wizard sheet (1282 x 759, November 27). Both earlier-run templates were unchanged. Sampled RGB values across the capture had to match the source before recognition. An initial attempt using implicit bitmap sizing misplaced the wizard sheet. Explicit physical-pixel rendering corrected the fixture.

| Complete scene | Continue request | Graphical X request |
|---|---|---|
| Diego Rewards | Windows OCR, click (1273, 423) inside the recorded button | No click |
| Wizard sheet | No click | Template, click (1070, 698) inside the close button |

The form verified the received mouse-down against hand-labeled bounds. On the wizard sheet a raw OCR search for X found an unrelated word box at (324,124). ResolveRecordedControlAsync requires artwork for graphical symbols. The text route checks exact recognized text before template fallback. All three Windows fixture tests passed in Release. Scope is two full scenes and earlier references; no game received input.

Generate reusable practice pages with `python tools/fixtures/target-practice/recorded_buttons.py`. The tool verifies reference-frame SHA-256 hashes and writes X.html and Continue.html under .local/target-practice/recorded-buttons. Both presets loaded and started in disposable Edge. The original Signal pairs and Signal relay drills open from drills.html. A browser smoke check completed six pairs using fixture-known matches and eight pointer swipes on the visible relay board. These verify drill mechanics; planner skill remains unmeasured.

## Signal Pairs and Signal Relay endurance, December 2

One Release Rust player and one isolated Edge process ran 104 consecutive deals: seed 1, twelve fresh random seeds, both drills, four passes. The driver selects the requested mode and seed to deal. It passes the entire viewport screenshot in BGRA to Maelstrom reflex, and dispatches the resulting pointer gesture to the disposable page. The player receives neither the seed nor DOM, route, hidden tiles or score. It locates tile regions in pixels, compares revealed glyph shapes in memory, and distinguishes the relay dot from the concentric ring by ink density. All-disabled tiles trigger the completion proposal. The independent scorer then checks the visible terminal status. Memory is cleared on deal while the process remains running.

| Drill | Verified completions | Action outcomes |
|---|---:|---|
| Signal Pairs | 52/52 | Six pairs each. Eight sessions took 8 attempts, 36 took 9 and eight took 10. |
| Signal Relay | 52/52 | All 416 legs advanced in 416 received gestures. No wrong swipe. |

Clean passes used 900 x 800 pixels. Resilience passes used 700 x 900, with one dropped gesture, one blank frame and one duplicate frame per session. Across 1,664 decision frames the player withheld input on 52 missing-board frames and waited on 104 unchanged observations. All 52 fault-injected sessions completed within the 64-frame session limit. For seed 1, attempts 3 and 4 were exploration misses; all six pairs were found on attempt 8.

Mismatches by action: {'explore-second': 156}.

Full per-frame receipt: `.local/signal-drills/1796242186248140500/sessions.jsonl`, SHA-256 `9a8c2669f5c51c37105a1d1941232679934f37844b88721f3e6585d45862ce8d`.

Build with `cargo build --release --offline --locked -p maelstrom-reflex --example signal_drills`. Repeat the measured course with `python tools/fixtures/target-practice/drill_benchmark.py --passes 4 --seeds 1 235141880 2599143541 2228998520 2739786937 1847178317 2029663550 3741540351 1241055283 3521005937 3738957696 3699833505 3255154868`. Eight additional runs on seed 1 and 2739786937 validated explicit per-frame mismatch labels and bounded edge sampling. These results cover the two drill layouts, their existing palette and the three stated faults. Skin changes, arbitrary occlusion, long-duration resource growth and live-game performance remain unmeasured.

## Three-hour visual endurance experiment, December 2 (complete)

The unmodified Rust player runs both drills in classic, ember and paper skins at 80%, 100% and 125% board zoom. Twenty-one seeds include the thirteen from the previous endurance run and eight new OS-generated seeds. Rotating the matrix assignment across passes makes each seed eligible for every condition. A single headless Edge process and Rust player serve the entire run. Every minute the driver records private bytes and resident memory for the player, Python adapter and browser process tree. A missing board for ten consecutive observations ends that deal; all other unfinished deals have a 64-frame limit. Fault injections continue on alternate passes. Expected game failures produce a nonzero driver exit after writing finished.json.

Run folder: `.local/signal-drills/1796243386196316300`. settings.json lists all seeds and PIDs. sessions.jsonl records attempts and per-frame observations. memory.jsonl contains the memory series. REPORT.md is refreshed by the read-only reporter. Reproduce with `python tools/fixtures/target-practice/drill_benchmark.py --skin-soak-hours 3 --holdouts 8` after building the release example. The harness uses the locally available psutil package only for memory instrumentation. Use soak_report.py on the run folder to recompute the report.

# Signal drills skin/scale soak (Complete)

Last recorded deal at 3.000 hours. Original and new seed results: {'original': {'deals': 10790, 'passed': 2399}, 'new': {'deals': 6629, 'passed': 1472}}.

| Drill | Skin | Scale | Pass/deals | Board missing at stop | Other unfinished | Wrong swipe | Bad recall | Exploration mismatch |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| pairs | classic | 80% | 0/968 | 0 | 968 | 0 | 27618 | 138 |
| pairs | classic | 100% | 968/968 | 0 | 0 | 0 | 0 | 2995 |
| pairs | classic | 125% | 0/968 | 0 | 968 | 0 | 29963 | 0 |
| pairs | ember | 80% | 0/968 | 968 | 0 | 0 | 0 | 0 |
| pairs | ember | 100% | 0/968 | 968 | 0 | 0 | 0 | 0 |
| pairs | ember | 125% | 0/967 | 967 | 0 | 0 | 0 | 0 |
| pairs | paper | 80% | 0/968 | 968 | 0 | 0 | 0 | 0 |
| pairs | paper | 100% | 0/968 | 968 | 0 | 0 | 0 | 0 |
| pairs | paper | 125% | 0/967 | 967 | 0 | 0 | 0 | 0 |
| relay | classic | 80% | 968/968 | 0 | 0 | 0 | 0 | 0 |
| relay | classic | 100% | 968/968 | 0 | 0 | 0 | 0 | 0 |
| relay | classic | 125% | 967/967 | 0 | 0 | 0 | 0 | 0 |
| relay | ember | 80% | 0/968 | 968 | 0 | 0 | 0 | 0 |
| relay | ember | 100% | 0/968 | 968 | 0 | 0 | 0 | 0 |
| relay | ember | 125% | 0/967 | 967 | 0 | 0 | 0 | 0 |
| relay | paper | 80% | 0/968 | 968 | 0 | 0 | 0 | 0 |
| relay | paper | 100% | 0/968 | 968 | 0 | 0 | 0 | 0 |
| relay | paper | 125% | 0/967 | 967 | 0 | 0 | 0 | 0 |

### Memory

179 samples through 180.0 minutes. MiB, sampled about once per minute. Edge sums its process tree; summed RSS includes shared pages. Warm drift compares median private bytes during minutes 5 to 15 with the last ten minutes. A drift estimate alone cannot establish a leak.

| Process | Private first / last / sampled peak | RSS first / last / sampled peak | Warm private drift |
|---|---:|---:|---:|
| rust | 0.7 / 4.9 / 4.9 | 3.8 / 7.9 / 7.9 | +0.2 |
| driver | 768.6 / 780.3 / 780.5 | 45.9 / 19.6 / 57.3 | +1.9 |
| edge | 302.9 / 318.4 / 335.0 | 611.7 / 362.4 / 611.7 | +4.5 |

Verified 10,800.437 seconds, 17,419 terminal deals, monotonic memory samples, maximum sampling interval 62.66 seconds, and empty driver stderr.
