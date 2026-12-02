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
