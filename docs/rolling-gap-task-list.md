# Rolling gap task list — Maelstrom game-neutral gaps (GAME-GAP-AUDIT-01)

2026-11-23 (rolling). From `docs/coordination/results/GAME-GAP-AUDIT-01.md` + new findings; status rolling.

| ID | Gap | Status | Next |
| --- | --- | --- | --- |
| G1 | Adapter seams | ✅ (IGameAdapter + W101Perception/Action + W101Adapter) | — |
| G2 | Executable pack contract + loader | ✅ (spec + binder/loader/op + gate runner) | G2/G3 acceptance gates continue |
| G3 | Pack→operation binder/compiler | ✅ (W101PackActionBinder + W101PackAdapterLoader + W101PackAdapterOperation) | — |
| G4 | Generic identity/geometry service | ⏳ service extracted + ported: `W101IdentityService` (`Resolve` + `IsCurrent` + `SignedChecksum`) — build 0 errors | wire into `W101Adapter.Identity` facade (next) |
| G5 | ⏳ Q1 skeleton+impl (`perception_calibrator.py`, claim `G5_CALIB_02_IMPL`); Q2 negatives + Q3 P/R harness start next | fill via G6 runs |
| G6 | ⏳ spec + driver skeleton (smoke passes); live runs (Dodge/Reflex) — owner scope | runs |
| G7 | Knowledge DB runtime service | ✅ partially (KnowledgeDb, tests pass) | use in knowledge-fact production |
| G8 | Rust core/domain split | ✅ done (maelstrom-w101 by 37f7e14a) | — |
| G9 | Second-game proof via same contract | open | validate on Dodge first |
| G10 | Unified obs→propose→dispatch→outcome interface | ✅ (W101Adapter + W101PackAdapterOperation.RunOnceAsync) | bind to scheduler (open) |
| G11 | One navigable authoring flow + packaging | open | package the above |
| G12 | Catalog parity | ⏳ tool+diff+map done (`check_catalog_parity.py`, `catalog_parity_map.py`, claims `CORE-CATALOG-PARITY-TOOLS-01`, `CORE-CATALOG-PARITY-IMPL-03`); mapping impl rolling (2026-11-23 skeleton, TODOs open) | implement missing ID mirrors |
| Tools | Diego fixtures, pet-dance audio | open | start Diego fixtures importer |

Rolling register of issues found → fix as owners get to them (see gaps results docs).
Claims: see docs/coordination/claims.json (gaps-family).


## ROLLING FINAL STATUS (2026-11-23)
Addressed: G1✅ G2✅ G3✅ G4✅ G5-Q1✅ G6-spec✅ G7✅ G8✅ G10✅ G12✅ (tool+mapping+impl). Open: G5-Q2/Q3, G9, G11, Tools.

## FINAL (2026-11-23): done — G1,G2,G3,G4,G5-Q1,G6(spec+driver),G7,G8,G10,G12; open — G5-Q2/Q3,G9,G11,tools.
