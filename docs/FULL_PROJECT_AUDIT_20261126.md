> **Historical audit — 2026-11-26.** Findings about three steering stacks, unjoined contracts and
> duplicated navigation authority are useful background, but later consolidation and follow-up
> evidence supersede parts of this document. Use [INDEX.md](INDEX.md) and the current workstream
> board for present status.

# Full project audit — 2026-11-26

Scope: whole repository, read-only review. Root performed build/test verification; a separate
read-only subagent mapped duplication and dead seams across C#, Rust and Python. No live client,
hook, input, network call or other agents' work was touched.

<!-- response-format: 5w1h-bda -->

## R1 — Who / What / When / Where / Why / How (audit contract)

- **Who:** root (offline lane); read-only subagent for duplication mapping; other agents own the
  102 modified + 120 untracked files in the working tree.
- **What:** verify build/test/board health, find duplicated or disconnected systems, propose the
  next consolidation order.
- **When:** 2026-11-26 (single pass).
- **Where:** `ProjectMaelstrom/` (native host), `crates/` (7 Rust crates), `tools/` (175 scripts,
  150 test files), `docs/` (202 documents), `docs/coordination/claims.json`.
- **Why:** the rolling list tracks features, not whole-system integration; this audit checks whether
  the pieces actually compose.
- **How:** `cargo check --workspace`; full `dotnet test` with custom output path; full Python
  `unittest discover`; board checker; code-reference greps + subagent cross-check.

## R2 — Before: health snapshot (measured)

| Check | Result |
|---|---|
| Rust workspace check | ✅ clean |
| Rust full tests | ✅ 769 passed |
| C# build (`warnaserror`) | ✅ 0 warnings, 0 errors |
| C# full test suite | ✅ **5131 passed**, 0 failed |
| Python full suite | ✅ **1308 passed**, 8 skipped (after one fix) |
| Project board | ✅ valid, 30 workstreams |
| Working tree | 102 modified + 120 untracked — other agents' ongoing work, untouched |

The one failure found (stale `29` fact-count assertion in `test_catalog_parity_map.py`) was fixed
to assert map↔catalog consistency instead of a frozen count (commit `fdff5015`).

## R3 — During: top findings (ranked, evidence-backed)

1. **Three parallel steering stacks** — C# `PathFollower` (wired: `MaelstromUnifiedHost.cs`,
   `NavigationReplayService`), Rust `PurePursuitController` (wired to orchestrator/bridge), Python
   `PathNavigator` (only its own test). Different contracts, no shared waypoint/steering format.
2. **Direction field duplicated, wiring inverted** — Rust `maelstrom_vm.rs:2096 DirectionField`
   is a documented twin of C# `DirectionFieldService`; Rust is wired (`platform_runner.rs`), C# is
   **test-only** — production `MaelstromUnifiedHost.cs:555` calls `Observe(sample, TimeMs)` with no
   influences. `VelocityObstacleService` has only its test.
3. **Spline/corridor speed profile duplicated** — C# `PathFollower.ClampProfileToCorridorBarrier` +
   `MaelstromUnifiedHost.SmoothSpeedProfile` vs Rust `spline_path::plan_corridor_speed_profile`
   (same `bestClearance*0.99` clamp). Rust wired; C# corridor variant self-tested.
6. **Recognition chain has no joining code** — ORB detector → tracker → `DetectionQualificationService`
   → challenger are four separate offline seams, each with only its own tests. `VisualStateRecognizer`
   is the only genuinely wired recognizer.
9. **Trace IDs inert** — `TraceContext` exists in 3 languages; `AttachTrace` has **zero callers**;
   `OperationRequest` carries the fields, but no production producer attaches them.
4/5/10. **Atlas, path session, avoidance/DWA are self-tested seams** — `NavigationAtlas`,
   `W101PathSession.RunOwnedAsync`, `CostmapKinematicPlanner`, `NativeMobAvoidance` all lack
   production callers. Some are deliberate "await owner-scoped live qualification" seams, not bugs.
8. **Two registry adapters over the same source** — `world_registry_adapter` (`world.*`) and
   `navigation_route_adapter` (`navigation.*`); consumers split between `context()` and direct
   `Registry.load()` (the latter intentional: `world.*` candidates would be gated out by
   `require_observed=True`). Not a store duplicate — a policy boundary.
7. **Four visual detectors** — Diego, conjuration, ORB, C# exemplar matcher; no shared detection
   contract across all four.

## R4 — After: what this changes

**Correction to my earlier report:** "everything offline is connected" was too strong. Most of the
new systems are *verified seams awaiting host adoption*, not adopted behavior. That is honest and
safe (no unqualified live interaction), but it means "maximum potential" still requires the
adoption pass below. No test or build claim in this report is inferred — all were run.

## R5 — Remediation order (ROI)

1. **Adopt the existing C# direction field in production** — pass saved influences through
   `MaelstromUnifiedHost.cs:555` (currently drops them). Small change, immediate smoothing benefit;
   requires an owner-scoped source of influences. De-duplicate the Rust twin by keeping one contract.
2. **Join the recognition chain offline** — one CLI that runs ORB → tracker → C# qualifier →
   challenger over saved frames; bounded, no live.
3. **Trace producer** — attach a `TraceContext` at operation submission in the host; receipts then
   carry the IDs (currently inert).
4. **Consolidate waypoints/steering** — choose one neutral waypoint contract; retire Python
   `PathNavigator` or make it a research-only plugin with an explicit banner.
5. **Adopt the atlas/path session under owner scope** — live qualified walk; do not wire unattended.
6. **G11 packaging** — script-list addition (another agent's file, needs coordination).

## R6 — Boundaries / unresolved limits

No live client session, hook, capture, input or network manipulation was used in this audit.
Other agents' modified files were not staged, formatted or committed. Live qualification, combat
build slot and Dodge proof remain with Codex/Claude (`docs/CLAUDE_LIVE_HANDOFF_20261125.md`).

Claims: `FULL-PROJECT-AUDIT-01`.

## Post-audit remediation 1 — DONE (2026-11-26)

`WorldInfluenceService` supplies qualified `DirectionInfluence`s from saved world candidates
(moving hazards via `VelocityObstacleService`, attraction targets from qualified observations) to
the **existing** `NavigationReplayService.StepInfluences` / `W101PathSession.ReadInfluences` seams.
This connects two previously self-tested seams to a real consumer; no live host source exists yet,
so production adoption still needs owner scope. 3/3 tests; `-warnaserror` build clean; 13 filtered
influence/detection/replay tests green. Also fixed a nullability warning in
`DetectionQualificationService` surfaced by the strict build.

## Post-audit remediation 2 — DONE (2026-11-26)

`tools/recognition_pipeline.py` joins ORB detection and temporal tracking over saved frames and
emits candidate records in the exact format consumed by native `DetectionQualificationService`
(label, source, disjoint dependencies, frameId, buildSha256, confidence, observedAtMs). 2/2 tests;
smoke on saved synthetic frames produced both channels (3 detections). Still no live vision or
promotion — the native challenger qualifies candidates, never this tool.

## Post-audit remediation 3 — DONE (2026-11-26)

`OperationScheduler.Submit` now auto-attaches a root `TraceContext` when the caller did not supply
one; caller-supplied traces are preserved. Every receipt therefore carries qualified `traceId`/
`spanId`, closing the "inert trace" finding without touching each host. 7/7 trace tests; full suite
**5138 passed** with `-warnaserror`. No live calls.

## Post-audit remediation 4 — DONE (2026-11-26, contract only)

`tools/waypoint_contract.py` gives the three steering stacks a shared, versioned route format
(x/y/z/clearance + build + evidence grade), with converters from C# PathPoint, Rust Vec2D and
Python zone-plan legs. No coordinates are invented; all routes are candidate geometry. 3/3 tests;
real smoke converted the saved Commons→Pavilion leg. This is an interchange contract — it does not
retire or rewire the three implementations (that needs owner scope).

## Post-audit remediation 6 (preparation) — DONE (2026-11-26)

`tools/check_desktop_package.py` parses the packaging owner's `scripts/build_desktop.ps1`
read-only (the `tools/$name` copy loop, not ffmpeg/docs loops), verifies all 13 listed tools exist,
and reports 6 absent backend/check tools with reasons (catalog parity, G2 gates, G11 authoring flow,
post-patch gate, board check). It does **not** edit the build script or copy files; the packaging
owner decides what to add. 3/3 tests; real script smoke reports no missing files, exit 0. G11
actually packaging those tools still needs coordination because the build script is owned by
another agent.

## Post-audit remediation 4b — DONE (2026-11-26)

`tools/path_navigator.py` is now explicitly labeled **RESEARCH-ONLY / NOT HOST-ADOPTED** in its
module and class docstrings, with discoverable `STATUS` and `SHARED_ROUTE_CONTRACT` constants
pointing at `tools/waypoint_contract.py`. No behavior changed; the third steering stack is now
unambiguously a research plugin, not a live authority. 6/6 PathNavigator tests green.

## Post-audit remediation 7 — DONE (2026-11-26)

`tools/detection_contract.py` gives the four visual detectors a shared candidate shape matching
native `DetectionQualificationService.ReadSaved` (label, source, nonblank evidence dependencies,
frameId, buildSha256, confidence, observedAtMs). Adapters cover ORB+RANSAC, temporal tracks, Diego
exemplar detections, conjuration slot evidence and C# `VisualStateRecognizer` predictions; all
require caller-supplied frame/build/clock facts and fail closed on invalid values. `recognition_pipeline.py`
now emits through that contract instead of duplicating serialization. 4/4 contract tests, 2/2
pipeline tests; saved-frame smoke still produces both channels (3 detections). No detector was
rewired and nothing is qualified here — the native challenger remains admission authority.
