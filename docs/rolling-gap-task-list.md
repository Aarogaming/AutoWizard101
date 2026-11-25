# Rolling gap task list — Maelstrom game-neutral gaps (GAME-GAP-AUDIT-01)

2026-11-23 (rolling). From `docs/coordination/results/GAME-GAP-AUDIT-01.md` + new findings; status rolling.

| ID | Gap | Status | Next |
| --- | --- | --- | --- |
| G1 | Adapter seams | ✅ (IGameAdapter + W101Perception/Action + W101Adapter) | — |
| G2 | Executable pack contract + loader | ✅ (spec + binder/loader/op + gate runner) | G2/G3 acceptance gates continue |
| G3 | Pack→operation binder/compiler | ✅ (W101PackActionBinder + W101PackAdapterLoader + W101PackAdapterOperation) | — |
| G4 | Generic identity/geometry service | ✅ service (`W101IdentityService`) + provider port + **adapter facade done** (`5a644f6d`: `Target` + fail-closed `IsTargetCurrent`; 11/11 tests) | — |
| G5 | Perception calibration + fixtures | ⏳ Q1 calibrator (`perception_calibrator.py`); **Q2 dataset v1 done** (`be8ad197`: `tools/fixtures/reader_negatives/v1/` golden labels, states/objects/actions/outcomes, 4/domain; 4 tests); Q3 P/R harness (`8cc8459a`, 7/7) | fill calib params via G6 live runs; grow negative datasets |
| G6 | ⏳ spec + driver skeleton (smoke passes); live runs (Dodge/Reflex) — owner scope | runs |
| G7 | Knowledge DB runtime service | ✅ partially (KnowledgeDb, tests pass) | use in knowledge-fact production |
| G8 | Rust core/domain split | ✅ done (maelstrom-w101 by 37f7e14a) | — |
| G9 | Second-game proof via same contract | open | validate on Dodge first |
| G10 | Unified obs→propose→dispatch→outcome interface | ✅ (W101Adapter + W101PackAdapterOperation.RunOnceAsync; **scheduler binding done** `77fd9c87`: `Submit(scheduler, IGameAdapter, binder)` + binder `Bind` populates `Bound`; 9/9 tests) | — |
| G11 | One navigable authoring flow + packaging | ⏳ **flow CLI + map done** (`ccc5f014`: `pack_authoring_flow.py` guide/new/check, `docs/AUTHORING_FLOW.md`, 5/5 tests); packaging gap recorded (gate runner not in `build_desktop.ps1` script list — owner's in-progress file) | packaging owner adds gate runner to script list; in-app UI integration |
| G12 | Catalog parity | ✅ tool+diff+**derived map done** (`503e1140`: `catalog_parity_map.py` v2 — 29 IDs, 25 aliases, 5 unavailable producers, 2 unwired circuit tools; 5/5 tests; claim `G12_PARITY_MAP_IMPL_04`) | — |
| Tools | Diego fixtures, pet-dance audio | ✅ env routing done (`757c98f7`: `.local/envs/dance` has PIL+cv2+numpy; fixtures generate + match committed v1 structure; diego 19/19, pet-dance audio 15/15 + 25/25 tests) | — |

Rolling register of issues found → fix as owners get to them (see gaps results docs).
Claims: see docs/coordination/claims.json (gaps-family).


## ROLLING FINAL STATUS (2026-11-23)
Addressed: G1✅ G2✅ G3✅ G4✅ G5-Q1✅ G6-spec✅ G7✅ G8✅ G10✅ G12✅ (tool+mapping+impl). Open: G5-Q2/Q3, G9, G11, Tools.

## FINAL (2026-11-23): done — G1,G2,G3,G4,G5-Q1,G6(spec+driver),G7,G8,G10,G12; open — G5-Q2/Q3,G9,G11,tools.

## PASS 2026-11-24 (offline, ROI order)
- G10 scheduler binding ✅ `77fd9c87` — `Submit(scheduler, IGameAdapter, binder)`; binder `Bind` now populates `Bound` (fixes loader→operation dispatch chain); 9/9 tests.
- G4 facade finish ✅ `5a644f6d` — `W101Adapter.Target` + fail-closed `IsTargetCurrent`; 11/11 tests.
- G12 derived parity map ✅ `503e1140` — `catalog_parity_map.py` v2 from real sources: 29 IDs, 25 aliases, 5 unavailable producers, 2 unwired circuit tools; 5/5 tests.
- G5-Q3 P/R harness ✅ `8cc8459a` — per-class P/R/F1, abstention=miss not FP, negatives/unknowns scored; 7/7 tests.
- Tools env routing ✅ `757c98f7` — dance env runs Diego fixtures + pet-dance audio (19/15/25 tests); committed fixtures stay pinned.
- G11 authoring flow slice ✅ `ccc5f014` — `pack_authoring_flow.py` (guide/new/check) + `docs/AUTHORING_FLOW.md`; packaging gap recorded for the script-list owner.
- Remaining: G5 calib params + negative datasets (need G6 live runs), G6 live runs + G9 Dodge proof (Codex — `docs/ROLLING_LIVE_CODEX_HANDOFF.md`), G11 packaging script-list addition + in-app UI integration (packaging owner / native follow-up).
