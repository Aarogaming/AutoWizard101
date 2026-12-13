# Robotics lessons for Maelstrom path smoothing (2026-11-26)

The user's analogy is accurate: Wizard101 waypoint chains are a polyline; a human-like route is
a **curved, speed-aware path**. Robotics has solved this problem; we should borrow *methods*,
not controllers that assume continuous actuators we don't have.

## What robotics teaches us — and what we already have

| Robotic idea | Maelstrom equivalent | State |
|---|---|---|
| Pure pursuit (lookahead arc) | `PurePursuitController`, `PathFollower` | ✅ have |
| Curvature / kinematic limits (`v`, `ω`, accel/decel, min turning radius, stopping distance) | `KinematicLimits` + `dynamic_window`, `min_turning_radius` | ✅ have, unused by path follower |
| Dynamic Window Approach / Timed Elastic Band local planning | `costmap_kinematics` trajectory evaluation + our weighted `DirectionFieldService` | 🟡 primitives, not composed |
| Potential fields (attract goal, repel obstacles) | `DirectionFieldService` (reagent attract, enemy/obstacle repel, goal clamp) | ✅ have (this session) |
| Spline path smoothing (Catmull-Rom / B-spline) | nav graph polyline → curve | ❌ missing — first slice |
| Velocity profiles (trapezoidal / S-curve), jerk limits | `TrajectoryStreamer` + Bezier/min-jerk (mouse trajectories) | 🟡 for cursor, not walking |
| Stanley controller / cross-track correction | `PathFollower` cross-track terms | 🟡 approximate |
| Confidence-gated localization | `CurrentLocationService` (candidate/fail-closed) | ✅ have |
| Replay-based parameter tuning | our experience loop (record→score→propose→qualify→adopt) | ✅ architecture, scoring pending |

## What we should **not** copy
Wheel odometry / SLAM, continuous velocity commands, feedback loops that write to the game's
movement state, unattended self-tuning, and anything that bypasses the single input owner. We
emit bounded key pulses and observe responses; smoothness must stay *verifiable*.

## Composition target (elegant path)

```
nav graph vertices (polyline)
  → Catmull-Rom / B-spline samples           (smooth curve through waypoints)
  → curvature check + speed scaling          (KinematicLimits: min turning radius)
  → speed-adaptive pure-pursuit lookahead    (PathFollower)
  → expiring forward/steer intentions        (existing scheduler + lease)
  → observed response + receipt              (doctrine P1/P5)
```

The weighted `DirectionFieldService` applies *within* this pipeline: influences bend the desired
heading while the spline/intent clamp keeps the path purposeful; it never replaces the goal.

## Order
0. Spline sampler + curvature guard (offline, this pass).
1. Curvature-based speed profile (S-curve) from `KinematicLimits`.
2. Feed smoothed samples into `PathFollower` and replay parity (C#/Rust).
3. Experience scoring (efficiency/smoothness/safety) over saved episodes.
4. Owner-scoped live qualification, then movement-profile promotion.

## Phase 0 status — DONE (2026-11-26)

`maelstrom_core::spline_path::smooth_polyline` samples a Catmull-Rom curve through reviewed
waypoints with a bounded sample count, then applies a three-point curvature guard. Degenerate
resultants, non-finite waypoints and invalid limits fail closed. 3/3 tests; `cargo check --workspace`
clean. The curve is a **candidate geometry** only: no clearance, reachability or movement
permission is inferred, and no input is sent.
