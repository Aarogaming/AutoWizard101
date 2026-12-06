# Signal drill skin and scale replay

The original three-hour baseline writes to `.local/signal-drills/1796243386196316300/`. It kept its original Rust executable and browser. The unchanged baseline and candidate shared machine resources during the comparison, so their timing and memory measurements are unsuitable for an isolated performance comparison.

The repaired player recognized the board in all 20 saved failure images (14 pair clicks and six relay swipes). These single frames test acquisition only. The end-to-end replay used the 21 baseline seeds and three additional seeds (4200300201 through 4200300203), with nine passes per seed, both drills, classic/ember/paper skins and 80/100/125 percent board scale. Viewports alternated between 900x800 and 700x900. The Rust player received full viewport BGRA frames. The fixture scored completion independently from the rendered result.

| Drill | Completed | Terminal stalls | Other observations |
|---|---:|---:|---|
| Signal Pairs | 216/216 | 0 | 750 exploration mismatches and 11 mistaken remembered matches |
| Signal Relay | 216/216 | 0 | 0 incorrect swipes |

Every seed completed both games in every skin/scale combination. The per-frame receipts are in `.local/signal-drills/1796245734084736100/sessions.jsonl`. Transient waits occurred during fault injection. This result qualifies the fixture across the tested scales at device scale factor one. It does not establish a three-hour memory result for the candidate.

The player uses the viewport background and grid geometry to locate the board, reads glyph contrast against the observed tile fill, and remembers each tile's own concealed appearance. An exposed but unsolved pair rules out that pairing for the rest of the deal. Two earlier experimental candidates and their receipts remain in runs 1796245616888847000 and 1796245688681212400.

The executable was built against the isolated baseline checkout using the changed example. The shared checkout build at the time was blocked by a missing KnowledgeDomainState initializer field. To repeat the comparison with a built player, run `python tools/fixtures/target-practice/drill_benchmark.py --matrix --player <exe> --passes 9 --seeds <seed-list>`.

## Signal drill three-hour comparison

Baseline 1796243386196316300, repaired 1796250561565075100. Both used the same 21 seeds and nine skin/scale combinations.

| Metric | Baseline | Repaired |
|---|---:|---:|
| deals | 17419 | 16353 |
| passed | 3871 | 16353 |
| stalls | 13548 | 0 |
| bad recall | 57581 | 0 |
| wrong swipe | 0 | 0 |
| exploration mismatch | 3133 | 28448 |
| rust peak private MiB / warm drift MiB | 4.9 / +0.2 | 6.0 / +0.4 |
| driver peak private MiB / warm drift MiB | 780.5 / +1.9 | 780.5 / +0.7 |
| edge peak private MiB / warm drift MiB | 335.0 / +4.5 | 368.7 / +19.3 |

Verified both terminal receipts: 16,353 completed deals for the repair. Memory samples span 10,800 seconds (180 candidate, 179 baseline). The runs partly overlapped on the same machine. The stalled baseline often ended before exploring any tiles, so raw exploration counts and throughput have different exposure. Browser warm drift merits an isolated repeat before attributing growth to the matcher. Warm drift compares median private bytes in minutes 5–15 to the final ten minutes.
