# Navigation: route build, follow, reagent detection and detour (plan, 2026-11-25)

Owner request: a navigation, pathing and route building/following system with reagent detection and detouring. This plan is based on a read-only
audit of the code (2026-11-25). Nothing here is built yet. It follows the primitives-to-loops plan (`PRIMITIVES_TO_LOOPS_PLAN.md`): movement steps
become catalog primitives, routes become data, and a route is run by one generic runner under the single input owner.

## What exists (verified by the audit)

| Capability | Live today | Offline only |
| --- | --- | --- |
| Turn to a heading | `navigation-visit --heading-radians` (`W101HeadingVisit.cs`, <= 4 turns, 0.06 rad) | - |
| Walk to one point ahead | `--feedback-waypoint` (`W101FeedbackVisit.cs` / Rust `waypoint_feedback.rs`, <= 3 pulses, <= 100 units; live: 95 units in The Hive ended 3.44 units off) | - |
| Walk until a zone change / an exact prompt | `--walk-until-loading`, `--until-interaction "<title>"` | - |
| Pose (x, y, z, yaw, zone) | `ui-tree-watch --include-pose-context` (PlayerHook; supervised only after the 2026-11-25 incident); one read ~3.7 s | `W101PathSession` stream decode (moving reader unqualified) |
| Record a walk | video + keys (`--record-w101-demonstration`, teaching recorder) | no pose sampling |
| Route data | - | `.nav` waypoint-graph decoder (`tools/w101_nav_graph.py`), zone-leg planner (`tools/w101_zone_route.py`), pure pursuit (`tools/path_navigator.py`) |
| Costs and detours | - | `costmap.rs` (`evaluate_detour_candidate`), `reagent_and_loot_collector.rs`, C# `OverworldOpportunityCollector` (selection only) |
| Reagent detection | **none** | **none** (no templates, no object-registry reader) |

## Target system

```
record (pose samples while you walk) ──► route JSON (zone, waypoints, transitions)
                                              │
follow: for each waypoint ─ turn (heading visit) ─ walk (feedback waypoint) ─ verify pose ─► next
                                              │ every step: look for reagents in the frame
detect reagent ──► detour budget (costmap / collector) ──► walk to it ──► harvest (interact) ──► verify ──► rejoin nearest waypoint
```

Invariants (unchanged): one input owner, countdown, takeover wins, cleanup verification, per-run owner go; pose reads are supervised and never cycled
during dialogue or cutscenes; no coordinate writes, speed or fly (movement is only the game's own keys).

## Phases

| Phase | Deliverable | Live proof (owner present, go per run) |
| --- | --- | --- |
| **N1. Route recorder** | Loop of short pose windows while you walk, each logging (x, y, z, yaw, zone, time); loading screens split legs; saves `routes/w101/<name>.json`. Reuses `run-segments.ps1` with pose context. Densify/check legs against the zone's `.nav` graph offline. | Walk a short Commons route; the saved waypoints overlay the `.nav` graph sensibly. |
| **N2. Route follower** | Generic runner: for each waypoint, heading visit then feedback-waypoint walk, stop on stall or heading error, verify arrival by pose; caps per segment kept; resume from the nearest waypoint after a stop. | Follow the recorded route segment by segment, then end to end, returning to Idle. |
| **N3. Reagent detector** | Templates of reagent world sprites cut from your own captures (same method that worked for Diego), matched in each fresh frame; an offline precision/recall check on held-out frames (`eval_reader_precision_recall.py`). | Observation only: the detector marks reagents correctly along a walked route. |
| **N4. Detour and harvest** | When a reagent is close to the route, apply the existing detour budget (`evaluate_detour_candidate` / collector), steer to it with heading + feedback walk, harvest with the interact primitive, verify (prompt gone / inventory or HUD change), then rejoin. Harvest mechanics (prompt vs. click) must be confirmed live first. | One supervised detour on a known reagent, then rejoin. |
| **N5. Loops** | Routes and detours as cards; chain into a farming loop with stop conditions. | Short supervised loop. |

## Known limits to solve along the way

- Pose reads take ~3.7 s, so recording is sparse (a point every few seconds) unless the moving-pose stream is qualified.
- Feedback walks cap at 100 units and 3 pulses; long legs need intermediate waypoints (from the recording or the `.nav` graph).
- Screen-to-world projection for a detected reagent is not available; first version steers by screen bearing and prompt/proximity, not coordinates.
- Combat interruptions on routes: combat stays off on build 12fe6958 until the combat-layout patch is applied.
