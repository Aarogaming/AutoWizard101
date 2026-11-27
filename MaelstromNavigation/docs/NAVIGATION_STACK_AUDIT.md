# Navigation / pathfinding / routing audit — 2026-11-25

Scope: Wizard101 navigation as a "Google Maps"-like system: where am I, where do I want to go,
what route connects them, how do I follow it, and how do I know I arrived. Read-only audit;
no live client, hook or movement was used.

## 1. What we already have (by Google Maps analogue)

| Maps concept | Maelstrom piece | Evidence / status |
| --- | --- | --- |
| **GPS + map matching** (where am I?) | `zone.name` fact from the reviewed UI-tree read; `NavigationSettledPose` / `W101PathSession.PathObservation` (x,y,z + **canonical** heading + same-clock timestamp); `NavigationIdentity` + `W101NavigationArchive` localization/binding epoch | Pose is supervised-only on build `12fe6958…`; no single joined "current location" fact |
| **Geocoding** (where to?) | `W101QuestIntent` parses objective → `quest.area` ("objective destination; **not** current location") + `quest.target`; `NavigationDestination` aliases; Python `ALIASES` in `w101_zone_route.py` | Three vocabularies, no canonical registry |
| **Road graph** | `.nav` archives decoded by `tools/w101_nav_graph.py` (Deimos-derived parser); `NavigationMap.Parse` (vertices/edges, SHA-256, `FindPath` BFS with blocked edges); saved summary `.local/navigation-audit-103/nav-structure-summary.json` (e.g. WizardCity-WC_Hub: 290 vertices, 1147 edges, exact payload consumed) | Graph parsing is tested and bounded; graph ≠ physical clearance |
| **Route planning** | C# `NavigationAtlas.Plan/PlanDynamic/PlanFromObservations` (evidence grades, connectors, dynamic corridor); Python `w101_zone_route.plan` (zone-level BFS + bindings + connector request); Rust `QuestRouteSynthesizer.plan_route` (quest chain → route, fast travel option) | Three planners, no shared route format |
| **Turn-by-turn** | C# `PathFollower` / `W101PathSession` (pure pursuit, turn −1/0/+1, expiry + independent release); Rust `NavigationSessionOrchestrator` (waypoint phases, `MobHazard`) | Real control loops, but waypoints come from an external caller |
| **Road conditions / avoidance** | `tools/path_navigator.py` (threat radii, hitboxes, 3-stage unstick FSM); Rust `MobHazard`; `NavigationFloorSheet` (ramp creases, rejects ambiguous topology); `NavigationConnectorGeometry` (portals) | Avoidance logic is offline research; no live qualification on this build |
| **Arrival confirmation** | `NavigationArrival` (coordinate / interaction prompt / zone transition), per-portal **new localization epoch**; `NavigationSettledPose` | Well-specified contract; not connected to quest completion |
| **Context bus** | backend registry + `context()`; `NavigationAtlas` evidence scope is explicitly process-independent | Available but unused by navigation consumers |

## 2. Gaps found

1. **Atlas is orphaned from the runtime.** `NavigationAtlas`/`NavigationMap` are referenced only by `W101NavigationArchive` and their own tests (13 navigation test files exist). `W101NavigationVisit` and `W101PathSession` receive waypoints from a caller — no runtime code plans a route through the atlas.
2. **No joined current-location fact.** Zone name, settled pose, and localization epoch live in separate surfaces; a consumer must join them and re-qualify each time.
3. **Destination vocabulary is split** between C# fact catalog (`quest.area`/`quest.target`), C# `NavigationDestination` aliases, and Python `ALIASES`.
4. **No cross-language route contract.** C# `NavigationRoute`, Rust `Vec<Vec2D>`/quest route, Python graph JSON cannot be handed between layers without ad-hoc conversion.
5. **Research tools are unqualified.** `zone_routes.py` has zero in-repo consumers and is explicitly "unqualified sketches"; `path_navigator.py` is a parallel controller that G-style work would eventually retire; `route_landmarks.py` is observation-only.
6. **Build gate.** On `12fe6958…` pose reading is supervised-only and combat reading is off; any turn-by-turn qualification must wait for a reviewed build/owner scope.
7. **No arrival→outcome link** from `NavigationArrival` to quest completion/loot verification (receipts only say what was sent).

## 3. What we can put together

A neutral navigation context in the backend registry, with one route contract consumed by every layer:

```
navigation.location   {zone, pose, heading, epoch, qualification, buildSha256}
navigation.destination{canonicalId, aliases, sourceFact, confidence}
navigation.route      {waypoints, evidenceGrade, source, buildSha256, qualification}
navigation.arrival    {kind, epoch, verified, observedUtcTicks}
```

- **Route adapter** converts `NavigationAtlas.NavigationRoute`, Python `w101_zone_route` output and Rust `QuestRoute` into that one schema.
- **Offline planner CLI** (`tools/navigation_plan.py`) takes saved graph + current location + destination (all from registry/candidate facts), emits a qualified route — no live contact.
- **C# consumer** reads the neutral route and feeds `W101PathSession`/`PathFollower`; `NavigationArrival` verifies arrival; registry records the receipt via `backend_adapter`.
- **Rust parity** `NavigationSessionOrchestrator` consumes the same route in offline replay.

## 4. Order to do it in

0. **Lock the vocabulary and qualification** (offline, this audit + tests): one canonical location/destination/route/arrival contract; never treat a graph path as clearance or permission.
1. **Neutral route schema + adapter** (offline): parse saved `.nav` summaries / archive data into registry entries with evidence grade; tests on existing saved artifacts.
2. **Offline planner** (offline): `navigation_plan.py` combining graph + `quest.area` + aliases + connector bindings; tests with synthetic and saved fixtures.
3. **Joined current-location service** (offline seam, live qualification later): zone + settled pose + epoch into one qualified fact; tests from saved observations only.
4. **C# consumer + arrival verification** (offline replay first): feed PathFollower from neutral route; assert arrival contract and cleanup; no live input.
5. **Rust orchestrator parity** (offline replay): same route → `NavigationSessionOrchestrator`; hazard/waypoint behavior parity.
6. **Live bounded qualification (Codex/owner)**: one supervised walk with target identity, countdown, cancellation, takeover, cleanup; then hazard/unstick qualification and retirement of the parallel `path_navigator.py` controller.
7. **In-app map/route preview UX** last — after the backend contract is qualified.

## 5. Boundaries (unchanged)
No coordinate-injection teleport, speed or movement-state mutation; no unattended movement jobs;
single input owner; focus/identity gates; user takeover always wins. Pose on `12fe6958…` stays
supervised. "Google Maps"-like means qualified route evidence — not infinite-world GPS.

Claims: `NAVIGATION-STACK-AUDIT-01`.

## Phase 1 status — DONE (2026-11-25)

`tools/navigation_route_adapter.py` converts saved nav summaries (`w101_nav_graph.py`) and
zone-route plans (`w101_zone_route.py`) into the neutral registry contract
(`navigation.route_contract`, `navigation.graph.<archive>`, `navigation.graph_index`,
`navigation.route.planned`). 4/4 tests. Real smoke: `.local/navigation-audit-103/nav-structure-summary.json`
→ `.local/live/navigation-registry.json`: two graphs (WizardCity Hub 290 vertices/1147 edges,
Pet Park) ingested as **candidate** entries with `qualifiedWalkableGraph: false`.
No live client or movement; a graph path is not clearance or permission.

## Phase 2 status — DONE (2026-11-25)

`tools/navigation_plan.py` combines a saved zone graph, `w101_zone_route.plan` aliases and
backend registry location/destination context into one candidate route record. 4/4 tests.
Real smoke: `.local/introspection/master-zone-map-121.json` (3517 nodes / 10742 edges,
`evidenceGrade=archive-candidate`, `runtimeEnabled=false`) planned Commons → Pet Dance:
found, 1 zone leg, `anchor: null` / `anchorStatus: missing-or-ambiguous`, qualification
candidate. Ingested into `.local/live/navigation-registry.json` via the phase 1 adapter.
No live client, movement or clearance claim.

## Phase 3 status — DONE (2026-11-25, offline seam)

`CurrentLocationService.Join(LocationSnapshot)` joins zone fact + settled pose pair
(`NavigationSettledPose`) + localization epoch (`NavigationIdentity`) into one qualified
`CurrentLocation`. Candidate only; missing/mismatched zone, missing pose or unsettled/stale
observations return `unknown` with a reason — never an invented position. 4/4 tests;
360 navigation/path/location/geometry tests green. Live pose qualification stays owner-scoped.

Build note: a live `ProjectMaelstrom.exe` held the normal output binaries, so tests were built
with `UseAppHost=false` + a separate `BaseOutputPath`. No process was stopped or touched.

## Phase 4 status — DONE (2026-11-25, offline replay)

`NavigationReplayService.Run` drives the real `PathFollower` and `NavigationArrivalGate` with
synthetic samples and returns a receipt (`offline-replay-only; no input sent, no gameplay
outcome verified`). 4/4 tests including Verified arrival, zone mismatch, empty inputs and
target-lifetime change; 352 navigation/path/location/arrival tests green. The live
`W101PathSession.RunOwnedAsync` still requires an admitted `GameInputLease` and is untouched.

## Phase 5 status — DONE (2026-11-25, offline parity)

`crates/maelstrom-w101/tests/navigation_parity_tests.rs` replays the same neutral route
(points (0,0) → (100,0); Rust Vec2D is 2D, z/clearance are not modeled) through
`NavigationSessionOrchestrator`: 3/3 tests (arrival like the C# phase 4 follower, combat
preemption, mob hazard → EvadingHazard). Dump: phases 1/1/4, indices 1/1/2, arrived=true.
`cargo check --workspace` clean. No live client, hook or input.

## World context pre-establishment — DONE (2026-11-26)

`tools/world_registry_adapter.py` converts saved W101 nav artifacts (zone map, candidate binding,
route plan) into backend `world.*` entries: evidence hashes, zones, aliases, connectors with
approach/arrival + evidence SHA-256, and routes with zoneSequence. All entries are `candidate`,
`runtimeEnabled: false`, and `requiresLocalAtlas: true` for connectors; artifacts with no route
fields never invent a route. 3/3 tests; real smoke on `master-zone-map-121.json` +
`commons-pavilion-route-122.json` produced 8 qualified world entries.

Still open before live motion: owner-scoped walk.

## Geocoding status — DONE (2026-11-26)

`tools/world_geocoder.py` resolves quest/destination text against the `world.zone.*` and
`world.alias.*` entries: canonical zone 1.0, registry alias 1.0, zone leaf 0.9, unique substring
0.6; unknown/ambiguous text stays unresolved with a reason. No coordinates or routes are invented.
4/4 tests; real smoke on `.local/live/world-registry.json` resolved Commons/Pet Dance/WC_Hub and
rejected "Nowhere". Claude's live handoff now points at this registry + geocoder as reference input.

## Native connector verification — DONE (2026-11-26)

`ConnectorQualificationService` feeds saved `world.connector.*` evidence (exact pose, vertex,
evidence digests, host-supplied evidence grade and destination anchor) through the real
`NavigationAtlas.PlanFromObservations` in an offline replay. A plan is produced only with a
settled pose, verified connectors, qualified corridor evidence and reviewed geometry; failures
carry the atlas's own rejection reason. 3/3 tests; 229 connector/navigation/atlas/location tests
green. No client, capture, lease or input.

## Arrival prompt vocabulary — DONE (2026-11-26)

`tools/arrival_prompt_registry.py` supplies versioned, build-gated prompt definitions with the
native `W101NavigationPrompt.Matches` discipline: trimmed, case-insensitive **exact** match only.
Wrong build, unknown text or ambiguity fail closed; no fuzzy matching. `world.prompt.*` backend
entries carry `RequiredPrompt` candidates for `NavigationDestination` population. 5/5 tests;
real smoke ingested the W101 "Dance Game" prompt for build `12fe…` into `.local/live/world-registry.json`.

## Native world consumption — DONE (2026-11-26)

`WorldRegistryReader.Read(path, expectedBuild, identity)` converts saved `world.*` entries into
native `NavigationDestination`s: prompt text becomes `RequiredPrompt`, aliases attach from the
registry, and `PromptVerified` stays false until an owned live observation qualifies it. Build
mismatch is reported; unqualified/foreign-build entries are ignored. 3/3 tests; 261 world/
navigation/connector/atlas tests green. No client, capture, lease or input.
