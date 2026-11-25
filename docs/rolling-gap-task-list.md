# Rolling gap task list — Maelstrom game-neutral gaps (GAME-GAP-AUDIT-01)

2026-11-23 (rolling). From `docs/coordination/results/GAME-GAP-AUDIT-01.md` + new findings; status rolling.

| ID | Gap | Status | Next |
| --- | --- | --- | --- |
| G1 | Adapter seams | ✅ (IGameAdapter + W101Perception/Action + W101Adapter) | — |
| G2 | Executable pack contract + loader | ✅ (spec + binder/loader/op + gate runner) | G2/G3 acceptance gates continue |
| G3 | Pack→operation binder/compiler | ✅ (W101PackActionBinder + W101PackAdapterLoader + W101PackAdapterOperation) | — |
| G4 | Generic identity/geometry service | ⏳ service extracted + ported: `W101IdentityService` (`Resolve` + `IsCurrent` + `SignedChecksum`) — build 0 errors | wire into `W101Adapter.Identity` facade (next) |
| G5 | Perception calibration + fixture tooling | ⏳ spec committed (`G5_PERCEPTION_CALIBRATION_FIXTURE_TOOLING.md`): Q1 calibrator skeleton, Q2 negatives/unknowns, Q3 per-class P/R harness — claim `CORE-G5-PERCEPTION-CALIBRATION-01` | Q1 calibrator skeleton next |
| G6 | Reaction-latency harness | open | measure capture→perception→decision→input→outcome p50/p95/p99 |
| G7 | Knowledge DB runtime service | ✅ partially (KnowledgeDb, tests pass) | use in knowledge-fact production |
| G8 | Rust core/domain split | ✅ done (maelstrom-w101 by 37f7e14a) | — |
| G9 | Second-game proof via same contract | open | validate on Dodge first |
| G10 | Unified obs→propose→dispatch→outcome interface | ✅ (W101Adapter + W101PackAdapterOperation.RunOnceAsync) | bind to scheduler (open) |
| G11 | One navigable authoring flow + packaging | open | package the above |
| G12 | Catalog parity (native vs MCP) | ⏳ live diff: native 29 facts (`JobFactCatalog`: area, dialogue, energy, health, interactionPrompt, inventory, …) vs MCP 24 tools — **MCP-only**: get_w101_facts, maelstrom_* (connect/observe/deal_job_card/propose_bazaar/read_circuit…); **native-only**: health/health.max/health.percent, mana…, energy…, potions…, gold.current, wizard.level, interactionPrompt… (name-asymmetry). Follow-up: implement missing ID mapping. | Implement missing ID mapping (follow-up claim) |
| Tools | Diego fixtures, pet-dance audio | open | start Diego fixtures importer |

Rolling register of issues found → fix as owners get to them (see gaps results docs).
Claims: see docs/coordination/claims.json (gaps-family).
