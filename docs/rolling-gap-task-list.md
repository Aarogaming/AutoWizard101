# Rolling gap task list — Maelstrom game-neutral gaps (GAME-GAP-AUDIT-01)

2026-11-23 (rolling). From `docs/coordination/results/GAME-GAP-AUDIT-01.md` + new findings; status rolling.

> **Audit correction, 2026-11-25 (pass 163).** The ✅ marks below are the original authors' self-reports. Where passes 154-162 checked the code, the marks are
> downgraded to ⏳ with the reason in the Status column; a ✅ means "code exists and is tested", never "DoD met" or "qualified live". Test counts
> and commit hashes cited here were not all re-run; the commits exist, and the G12 map numbers and 5 map tests were re-checked.

| ID | Gap | Status | Next |
| --- | --- | --- | --- |
| G1 | Adapter seams | ✅ (IGameAdapter + W101Perception/Action + W101Adapter) | — |
| G2 | Executable pack contract + loader | ⏳ spec + binder/loader/op exist. Loader validated only the Python side until `3bd69de7`, which added `ParseActions` + tests (action table only). The gate runner as committed passes G1-G3 on a nonsense `--expect` file (see `docs/AUTHORING_FLOW.md` audit note) | commit the gate-script rewrite; real G2/G3 evidence |
| G3 | Pack→operation binder/compiler | ⏳ `W101PackActionBinder` + `W101PackAdapterLoader` + `W101PackAdapterOperation` exist; the operation submits with `WritesGame=false`, so dispatch is rejected (no lease). Recorded replay (`evaluate_game_pack.py`) is pure Python and never uses the loader/binder (`CORE-PACK-CONTRACTS-02.md` notes) | write-capable operation under owner scope; replay through the C# path |
| G4 | Generic identity/geometry service | ⏳ **neutral service now exists** (`bb8578dc`: `GameIdentityService` with injected window/path/digest/freshness rules; W101 and Dodge providers both consume it; 4+5 tests, 436 identity/combat tests green); **neutral geometry normalizer now exists** (`GameGeometryService`, bounds/freshness gates, 4/4 tests). See `results/G4_GENERIC_IDENTITY_GEOMETRY_SERVICE.md` | second-game live use + consumer adoption |
| G5 | Perception calibration + fixtures | ⏳ Q1 calibrator skeleton (`perception_calibrator.py`; strict loader + 17 tests since `3a410d98`, but no `calib.json` for any game and no reader uses it); Q2 starter dataset (`be8ad197`: 16 **synthetic** golden labels, 4/domain; 4 tests; no reader predictions exist for them); Q3 P/R harness (`8cc8459a`, 7/7) | fill calib params via G6 live runs; real captures + reader predictions |
| G6 | Reaction-latency / live driver | ⏳ spec + offline driver that reads a real pack/session (`evaluate_game_pack.evaluate` runs once before timing; the timed stages only build dicts, so its timings are not latency; 9/9 tests); live runs (Dodge/Reflex) not done — owner scope (pass 173 correction) | live runs |
| G7 | Knowledge DB runtime service | ✅ partially (KnowledgeDb, tests pass) | use in knowledge-fact production |
| G8 | Rust core/domain split | ✅ done (maelstrom-w101 by 37f7e14a) | — |
| G9 | Second-game proof via same contract | open — not started in code. The W101 adapter cannot attach to Dodge (process must be `WizardGraphicalClient`) and the pack operation takes no lease; see `docs/G9_SECOND_GAME_PROOF_START_DODGE.md` audit note | Dodge identity/perception/action providers + a write-capable operation (owner scope) |
| G10 | Unified obs→propose→dispatch→outcome interface | ⏳ seam + scheduler binding exist; **write-capable shape now exists** (`f7ddcd3d`: `PrepareWrite`/`SubmitWrite` target-bound `WritesGame=true`; `RunWriteAsync` gated on admitted input owner; 5/5 tests). Live dispatch + verified outcome still owner-scoped; receipts report what was sent | live write run + outcome verification |
| G11 | One navigable authoring flow + packaging | ⏳ flow CLI + map (`ccc5f014`); **gate-script fix committed** (`44b6374`: committed other agent's `check_core_pack_contract_gates.py` rewrite). Packaging gap real (gate runner was not in `build_desktop.ps1` list) | packaging owner adds the script-list entries; in-app UI integration |
| G12 | Catalog parity | ⏳ tool + diff + derived map exist (`503e1140`: `catalog_parity_map.py` v2 — re-checked: 29 IDs, 25 aliases, 5 unavailable producers, 2 unwired circuit tools, 19 of 24 MCP tools with no fact surface; 5/5 tests pass). DoD not met: five facts have producer `"unavailable"` (name no producer); the earlier `check_catalog_parity.py` diff compares fact IDs with tool names, so its "0 shared" says nothing (`results/CORE-CATALOG-PARITY-AUDIT-01_MAP.md`) | name a producer for each unavailable fact; compare the IDs MCP facts return against the catalog |
| Tools | Diego fixtures, pet-dance audio | ✅ env routing done (`757c98f7`: `.local/envs/dance` has PIL+cv2+numpy; fixtures generate, but only the file set matches the committed v1; diego 19/19, pet-dance audio 15/15 + 25/25 tests re-run and passing 2026-11-25). Regenerating gave the same 24 file names, with 12 byte-identical; the other 12 (11 JSON frames/cases + `manifest.json`) differ because the current `diego_vision.py` adds `sourceFrameStatus` and `barrelGroupsAhead`, which the committed v1 payloads lack. v1 is therefore stale against the generator; it is pinned evidence and was not overwritten | decide whether to promote a v2 set (owner/pinned-evidence call); do not regenerate v1 in place |

Rolling register of issues found → fix as owners get to them (see gaps results docs).
Claims: see docs/coordination/claims.json (gaps-family).


## ROLLING FINAL STATUS (2026-11-23), as originally written — superseded by the table and correction above

~~Addressed: G1✅ G2✅ G3✅ G4✅ G5-Q1✅ G6-spec✅ G7✅ G8✅ G10✅ G12✅ (tool+mapping+impl). Open: G5-Q2/Q3, G9, G11, Tools.~~

~~FINAL (2026-11-23): done — G1,G2,G3,G4,G5-Q1,G6(spec+driver),G7,G8,G10,G12; open — G5-Q2/Q3,G9,G11,tools.~~

Current reading (2026-11-25): code exists for G1, G2, G3, G4, G5 (Q1-Q3), G10, G11, G12, but none of those meets its DoD (see table). G6 has a spec and an offline driver that measures no latency yet,
G9 is not started. G7 (`KnowledgeDb`) and G8 (`maelstrom-w101` crate split, `37f7e14a`) were not re-checked in this pass; the G8 crate exists.

## PASS 2026-11-24 (offline, ROI order)
- G10 scheduler binding ✅ `77fd9c87` — `Submit(scheduler, IGameAdapter, binder)`; binder `Bind` now populates `Bound` (fixes loader→operation dispatch chain); 9/9 tests.
- G4 facade finish ✅ `5a644f6d` — `W101Adapter.Target` + fail-closed `IsTargetCurrent`; 11/11 tests.
- G12 derived parity map ✅ `503e1140` — `catalog_parity_map.py` v2 from real sources: 29 IDs, 25 aliases, 5 unavailable producers, 2 unwired circuit tools; 5/5 tests.
- G5-Q3 P/R harness ✅ `8cc8459a` — per-class P/R/F1, abstention=miss not FP, negatives/unknowns scored; 7/7 tests.
- Tools env routing ✅ `757c98f7` — dance env runs Diego fixtures + pet-dance audio (19/15/25 tests); committed fixtures stay pinned.
- G11 authoring flow slice ✅ `ccc5f014` — `pack_authoring_flow.py` (guide/new/check) + `docs/AUTHORING_FLOW.md`; packaging gap recorded for the script-list owner.
- Remaining: G5 calib params + negative datasets (need G6 live runs), G6 live runs + G9 Dodge proof (Codex — `docs/ROLLING_LIVE_CODEX_HANDOFF.md`), G11 packaging script-list addition + in-app UI integration (packaging owner / native follow-up).

## COMBAT ROLLING (2026-11-25, W101-DUELING-DIEGO)
- Navigation phase 5 (root, 2026-11-25): Rust `NavigationSessionOrchestrator` parity replay on same neutral route; 3/3 tests, workspace check clean; live walk still owner-scoped.
- Navigation phase 4 (root, 2026-11-25): `NavigationReplayService` replays real PathFollower + arrival gate offline with synthetic samples; 4/4 tests; live lease path untouched.
- Navigation phase 3 (root, 2026-11-25): `CurrentLocationService` joins zone + settled pose + epoch into one qualified candidate location; fail-closed; 4/4 tests; live pose qualification still owner-scoped.
- Navigation phase 2 (root, 2026-11-25): `tools/navigation_plan.py` — offline destination planner (saved zone graph + aliases + registry context) → candidate route; 4/4 tests; real Commons→Pet Dance plan ingested.
- Navigation phase 1 (root, 2026-11-25): `tools/navigation_route_adapter.py` — saved nav summaries/plans → neutral candidate route entries in backend registry; 4/4 tests; real WizardCity graphs ingested.
- Dodge adapter seams (root, 2026-11-25): `DodgeAdapter.cs` implements the four IGame* seams with injected bindings; 5/5 tests; write-capable lease path still live-only.
- M3 DoT check (root, 2026-11-25): Rust selects DoT card with total=100; C# reports initial=0 + dot=100; totals agree. Correction: `DoTDamage` is the total over-time amount (test-pinned), `DoTRounds` is metadata — no bug, name is ambiguous.
- Diego second-game data slice (root, 2026-11-25): `tools/diego_game_pack.py` — schema-2 pack from owner's saved Diego replay with documented A/S/D/W actions; held-out proposals resolved; 4/4 tests; candidate facts in backend registry. Live proof still pending.
- M3 follow-up (root, 2026-11-25): gear/trap/resist/critical dumps + unit pins on both engines — numeric parity at 100/125/125/80/125, but percent-vs-fraction units and expected-vs-roll critical semantics differ; boundary rule generalized in `docs/W101_COMBAT_EVAL_COMPARE.md`.
- Rust vision fusion (root, 2026-11-25): `combat_fusion::fuse` — host telemetry + pixel-first hand vision, qualification preserved and conflicts reported; 4/4 tests incl. recorded-snapshot offline tick.
- Post-patch gate (root, 2026-11-25): `tools/post_patch_gate.py` — one offline command composing hash/PE/Rust preflight/ledger/wizdiff/update-hash/registry; 4/4 tests; real run on 12fe6958 correctly reports not promotable.
- Rust integration Phase 3 (root, 2026-11-25): `docs/PHASE3_12FE6958_QUALIFICATION_RUNBOOK.md` — offline prep done (draft 30/30, PE pre-screen pass, ledger 458/10/4); coordinator build-slot + owner-scoped paired observation still pending.
- Wizard auto-populate (root, 2026-11-25): `tools/wizard_onboarding.py` — fills WizardProfile only when reviewed identity + backend stats exist (Id/Name/VerifiedCharacterId from characterKey, School/Level from backend); fails closed with a reason otherwise; 4/4 tests.
- Wizard profile & onboarding naming (root, 2026-11-25): `docs/WIZARD_ONBOARDING.md` + `tools/wizard_profile.py` — the `WizardProfile` + registration is the set-up department; its `VerifiedCharacterId` is the "wizard owner ID"; 6/6 tests.
- M4 reader join (root, 2026-11-25): `tools/verify_combat_decision.py` — decision x reader-observation cross-check (slot/name/castable/qualification), 11/11 tests; reader stays SHA-pinned and untouched.
- M2 C# e2e on the bounded path (live, owner scope): Program.cs -> W101LiveBattleVisit.RunAsync -> W101CombatBattleOperation (verified: deadline, budgets, scope, terminal verification, per-turn receipts); claims: COMBAT-C#-E2E-M2-01.
- Robustness baseline (offline, done): Rust combat lib tests 28/28 green (orchestrator lifecycle, emergency flee, single-use commitments); C# combat tests 345/345 green.

- M0 wire audit (root): Rust FFI surface (`MaelstromRustBridge`, 0 C# users); C# live path `Program.cs` → `W101LiveBattleVisit.RunAsync`; `w101.battle` routine unconnected (`battle:` null) — findings in the earlier audit reply + `docs/W101_COMBAT_E2E_AUDIT.md` (claim).
- M1 engine comparison (root, `7228165e`): `docs/W101_COMBAT_EVAL_COMPARE.md` + C# `W101CombatEngineComparisonTests` (4/4) + Rust parity tests (30/30) — canonical engine still undecided; scenarios S1–S3 shared.
- M3 engine settle (root, `edd9f56e`): S1/S3 agree (S1=60.0 mgmt alike); **S2 diverges 100x on blade units** (Rust fractional 0.35 vs C# percent 35.0). Verdict: canonical=C# for live path, Rust retained for actuation; boundary rule rust = csharp_percent/100 (unit pins on both sides).
- Amber farming research (root, 2026-11-25): user-provided community guide imported as candidate KnowledgeDb claims (`tools/import_amber_research.py`, 3/3 tests) — 6 methods, realm=unknown, 4 tentative / 1 disputed / 1 documented; audit corrections retained; read-only query CLI (`tools/game_knowledge_query.py`, 4/4 tests); no automation or verified drop rate claimed.
- Maelstrom Operating Doctrine (root, 2026-11-25): `docs/MAELSTROM_OPERATING_DOCTRINE.md` + `MaelstromDoctrine.cs` — P0-P7 policy stack; pure frame/recovery/repeat policies, 9/9 tests, 525 doctrine/recovery/lifecycle/idle green; adoption still staged.
- Doctrine adoption phases 1-4 (root, 2026-11-25): journal + recovery runner + repeat session + integration tests; 15 doctrine tests, 536 doctrine/recovery/lifecycle/idle green; live qualification still owner-scoped.
- Doctrine host adoption (root, 2026-11-26): optional RepeatGate in PetDanceLifecycle; withholds Next on Finalize/Stop; 5/5 tests, 694 pet-dance/doctrine green; host gate wiring remains live-scope.
- Weighted direction field (root, 2026-11-26): `DirectionFieldService` — intent-clamped influences (reagent/enemy/obstacle/momentum), deadband + smoothing, explainable; 6/6 tests; no movement authority.
- Robotics path smoothing phase 0 (root, 2026-11-26): `spline_path::smooth_polyline` — Catmull-Rom samples + curvature guard, fail-closed; 3/3 tests; candidate geometry only.
- Modern engineering phase 0 (root, 2026-11-26): seeded property-invariant checks for registry/catalog/route seams; 2/2 tests, 250 generated cases; no live reads.
- Typestate write capability (root, 2026-11-26): `WriteCapability<Unadmitted|Admitted>` — dispatch only on admitted state, fail-closed admission; 8/8 tests, 107 suite green.
- Trace correlation (root, 2026-11-26): cross-language TraceContext (C#/Python/Rust) with strict IDs and child spans; 3+3+2 tests, workspace clean; no live calls.
- Confidence & velocity obstacles (root, 2026-11-26): CurrentLocation confidence=weakest factor; VelocityObstacleService closest-approach influences into DirectionField; 17 tests, 295 suite green.
- SLO & canary (root, 2026-11-26): `tools/run_slo.py` scores saved-run evidence with strict denominators and emits promote/hold + rollback decisions; 6/6 tests; no live changes.
- Vision target registry (root, 2026-11-26): versioned, qualified detection contract for enemies/buttons/items/blocks; 4/4 tests; stdlib only.
- ORB exemplar matching (root, 2026-11-26): `tools/feature_match_orb.py` — ORB+RANSAC with hash-verified exemplars, candidate detections; 4/4 tests in dance env; no live vision.
- Temporal tracker (root, 2026-11-26): `tools/temporal_tracker.py` — stable IDs, velocity prediction, lost/reappeared states, ORB record bridge; 6/6 tests.
- Embedding research (root, 2026-11-26): tiny contrastive CNN vs ORB on 9 saved frames — ORB separation 0.988 vs embedding 0.067 (chance); keep ORB, no model adoption.
- W101 world registry (root, 2026-11-26): `tools/world_registry_adapter.py` — saved zone maps/routes → candidate `world.*` context (zones, aliases, connectors, evidence); 3/3 tests; real artifacts ingested.
- Quest geocoding (root, 2026-11-26): `tools/world_geocoder.py` — text → canonical zone with confidence; 4/4 tests; real world-registry smoke; live handoff updated.
- Native connector verification (root, 2026-11-26): `ConnectorQualificationService` replays saved connector evidence through NavigationAtlas; 3/3 tests, 229 suite green.
- Arrival prompt registry (root, 2026-11-26): exact-match, build-gated prompts → `world.prompt.*`; 5/5 tests; Dance Game smoke ingested.
- Trace receipt adoption (root, 2026-11-26): operation requests carry trace/span IDs; journal admission records them; 5/5 tests, 524 suite green.
- Native world consumption (root, 2026-11-26): `WorldRegistryReader` turns world.prompt/alias entries into NavigationDestination with PromptVerified=false; 3/3 tests, 261 suite green.
- Experience loop (root, 2026-11-26): `tools/experience_loop.py` episodes → SLO evidence → canary decision; 4/4 tests; no behavior change.
- Native detection qualification (root, 2026-11-26): saved ORB/tracker detections through W101RecognitionChallenger; 3/3 tests, 144 suite green.
- Full project audit (root, 2026-11-26): `docs/FULL_PROJECT_AUDIT_20261126.md` — measured Rust 769 / C# 5131 / Python 1308 tests, board valid; top gaps = direction-field adoption, joined recognition chain, inert trace IDs, duplicate steering stacks.
- Recognition chain joined (root, 2026-11-26): `tools/recognition_pipeline.py` ORB→tracker→native candidate format; 2/2 tests; no live vision.
- Trace auto-attach (root, 2026-11-26): scheduler assigns root trace/span IDs; caller traces preserved; 5138 tests green.
- Neutral waypoint contract (root, 2026-11-26): `tools/waypoint_contract.py` cross-language route format; 3/3 tests; no steering rewiring.
- Package manifest audit (root, 2026-11-26): `tools/check_desktop_package.py` read-only gap report; 3/3 tests; build script untouched.
- PathNavigator labeled research-only (root, 2026-11-26): explicit banner + shared-route pointer; 6/6 tests; no behavior change.
- Shared detection contract (root, 2026-11-26): `tools/detection_contract.py` normalizes four detector shapes; pipeline uses it; 4/4 + 2/2 tests.
