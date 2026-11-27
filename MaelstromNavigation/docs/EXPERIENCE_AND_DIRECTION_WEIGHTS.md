# Experience building & weighted direction — design (2026-11-26)

Goal: Maelstrom should **refine itself from evidence**, not grow bespoke per-feature hacks. Two
parts: (1) one weighted direction field that makes movement smooth and purposeful, (2) an
offline experience loop that tunes weights with qualification and rollback.

## 1. Direction as a variable system (not another controller)

A `DirectionField` is a weighted sum of candidate influences over one intended direction:

```
goal        → base unit vector toward the active waypoint/destination (intent; hard constraint)
enemy       → repel vector from a fresh MobHazard, weight by confidence/distance (negative)
obstacle    → repel from verified geometry/clearance gaps (negative)
reagent     → attract toward a freshly observed reagent candidate (positive, bounded)
momentum    → low-pass of previous output heading (smoothness / elegance)
```

Result is a **desired heading**, with:
- `goalDeviationLimit` clamping how far influences may bend the intent — **the goal never gets forgotten**;
- `deadband`/hysteresis so small noisy influences don't cause oscillation;
- `smoothingAlpha` low-pass for natural, fluid motion;
- full `rationale` (which influence moved the heading, by how much) — explainable, not a black box.

No influence is authority: each is a candidate fact with source/time/confidence, read from the
backend registry via `context()`. The existing `PathFollower` / `PurePursuitController` still
turn a desired heading into bounded key/steering intentions — the field only changes *where it
wants to go*, not *who owns the input*.

## 2. Experience loop (offline, versioned, reversible)

1. **Record** — every run writes an episode: observations, active influences/weights, intended
   direction, actual commands, observed response, outcome and cleanup receipts.
2. **Score** — path efficiency (distance/time vs plan), smoothness (jerk/turn count), safety
   (near-misses, stops, recoveries), goal completion. No score without a receipt.
3. **Propose** — a new `MovementProfile` version with deltas to weights/gains/deadband. Only
   parameters change; never code or pack permissions.
4. **Qualify** — replay the saved episodes through the real follower against the baseline;
   require improvement on efficiency and safety with no regression in goal completion.
5. **Adopt** — owner/coordinator approves a profile version; runtime reads it from the registry
   via `context()`; previous version remains for instant rollback.

Experience is therefore *compiled evidence*, not self-modifying behavior. Unattended learning
or live parameter changes are excluded.

## 3. Order

0. Pure `DirectionFieldService` + tests (this pass) — weighted vector, intent clamp, smoothing.
1. Episode recorder/receipt seam; score functions on saved runs.
2. Profile versioning in backend registry + replay A/B harness.
3. Native adoption: field feeds a desired heading into `PathFollower`; doctrine P0–P7 still govern.
4. Live bounded qualification (owner/Claude), then profile promotion.

## Boundaries
No coordinate injection, speed/fly/movement-state mutation, unattended repetition, or network
writes. Goal/intent and takeover always override influences.

## Phase 0 status — DONE (2026-11-26)

`DirectionFieldService.Resolve` combines candidate influences (reagent attraction, enemy/obstacle
avoidance, momentum) into a desired heading; deviation from the active goal is hard-clamped,
deadband prevents oscillation, and smoothing low-passes the output. Every result carries a
rationale; degenerate/near-zero resultants keep the goal; unqualified influences and non-finite
inputs fail closed. 6/6 tests; 358 direction/navigation/path/doctrine tests green. It moves
nothing — `PathFollower` still owns bounded steering.
