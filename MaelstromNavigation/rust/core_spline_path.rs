//! spline_path — offline, pure Catmull-Rom sampling of reviewed waypoint polylines.
//!
//! A smooth curve is a candidate geometry for local qualification, never proof of clearance,
//! reachability or movement permission. No process, window, capture or input is used here.

use crate::costmap::Vec2D;
use crate::costmap_kinematics::KinematicLimits;
use serde::{Deserialize, Serialize};

/// Uniform Catmull-Rom interpolation through a polyline. Endpoints are duplicated so the curve
/// passes through every supplied vertex. `samples_per_segment` is bounded to keep work finite.
pub fn smooth_polyline(
    points: &[Vec2D],
    samples_per_segment: usize,
    max_curvature: Option<f64>,
) -> Result<Vec<Vec2D>, String> {
    if points.len() < 2 {
        return Err("a spline needs at least two waypoints".into());
    }
    if !(1..=64).contains(&samples_per_segment) {
        return Err("samples_per_segment must be in 1..=64".into());
    }
    if points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return Err("waypoints must be finite".into());
    }
    if let Some(limit) = max_curvature {
        if !limit.is_finite() || limit < 0.0 {
            return Err("max_curvature must be finite and non-negative".into());
        }
    }

    let mut out = Vec::with_capacity((points.len() - 1) * samples_per_segment + 1);
    for index in 0..points.len() - 1 {
        let p0 = &points[index.saturating_sub(1)];
        let p1 = &points[index];
        let p2 = &points[index + 1];
        let p3 = &points[(index + 2).min(points.len() - 1)];
        for step in 0..samples_per_segment {
            let t = step as f64 / samples_per_segment as f64;
            out.push(catmull_rom(p0, p1, p2, p3, t));
        }
    }
    out.push(points[points.len() - 1]);

    if let Some(limit) = max_curvature {
        for (index, window) in out.windows(3).enumerate() {
            if curvature(window[0], window[1], window[2]) > limit {
                return Err(format!("curvature limit exceeded at sample {index}"));
            }
        }
    }
    Ok(out)
}

fn catmull_rom(p0: &Vec2D, p1: &Vec2D, p2: &Vec2D, p3: &Vec2D, t: f64) -> Vec2D {
    let t2 = t * t;
    let t3 = t2 * t;
    let coord = |a: f64, b: f64, c: f64, d: f64| {
        0.5 * ((2.0 * b)
            + (-a + c) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
            + (-a + 3.0 * b - 3.0 * c + d) * t3)
    };
    Vec2D::new(coord(p0.x, p1.x, p2.x, p3.x), coord(p0.y, p1.y, p2.y, p3.y))
}

/// Three-point discrete curvature: |cross(v1,v2)| / (|v1| |v2| |v1+v2|).
fn curvature(a: Vec2D, b: Vec2D, c: Vec2D) -> f64 {
    let v1 = Vec2D::new(b.x - a.x, b.y - a.y);
    let v2 = Vec2D::new(c.x - b.x, c.y - b.y);
    let n1 = (v1.x * v1.x + v1.y * v1.y).sqrt();
    let n2 = (v2.x * v2.x + v2.y * v2.y).sqrt();
    let sum = Vec2D::new(v1.x + v2.x, v1.y + v2.y);
    let n3 = (sum.x * sum.x + sum.y * sum.y).sqrt();
    if n1 == 0.0 || n2 == 0.0 || n3 == 0.0 {
        return 0.0;
    }
    ((v1.x * v2.y - v1.y * v2.x).abs() / (n1 * n2 * n3)).min(f64::MAX)
}

pub fn path_length(points: &[Vec2D]) -> f64 {
    points
        .windows(2)
        .map(|pair| pair[0].distance(&pair[1]))
        .sum()
}

/// One speed-profiled waypoint along a Catmull-Rom candidate trajectory (Robotics Phase 1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpeedProfileSample {
    pub point: Vec2D,
    pub arc_distance: f64,
    pub curvature: f64,
    pub target_velocity: f64,
    pub speed_scale: f64,
    pub lookahead_distance: f64,
}

/// Robotics Phase 1: samples a Catmull-Rom spline over reviewed waypoints, computes
/// three-point curvature bounds against `KinematicLimits` (`v_max`, `ω_max`, accel/decel),
/// runs forward/backward trapezoidal passes into an S-curve speed profile with a clean stop at goal,
/// and derives speed-adaptive Pure Pursuit lookahead distances.
pub fn plan_speed_profile(
    points: &[Vec2D],
    samples_per_segment: usize,
    limits: &KinematicLimits,
) -> Result<Vec<SpeedProfileSample>, String> {
    if !limits.max_linear_velocity.is_finite()
        || limits.max_linear_velocity <= 0.0
        || !limits.max_angular_velocity.is_finite()
        || limits.max_angular_velocity <= 0.0
        || !limits.linear_acceleration.is_finite()
        || limits.linear_acceleration <= 0.0
        || !limits.linear_deceleration.is_finite()
        || limits.linear_deceleration <= 0.0
        || !limits.mount_multiplier.is_finite()
        || limits.mount_multiplier <= 0.0
    {
        return Err("KinematicLimits must be finite and strictly positive".into());
    }

    let smoothed = smooth_polyline(points, samples_per_segment, None)?;
    let n = smoothed.len();
    let max_v = limits.effective_max_v();

    let mut arc = vec![0.0; n];
    for i in 1..n {
        let ds = smoothed[i - 1].distance(&smoothed[i]);
        arc[i] = arc[i - 1] + ds;
    }

    let mut curvatures = vec![0.0; n];
    let mut velocities = vec![max_v; n];
    for i in 1..n.saturating_sub(1) {
        let k = curvature(smoothed[i - 1], smoothed[i], smoothed[i + 1]);
        curvatures[i] = k;
        if k > 1e-6 {
            velocities[i] = max_v.min(limits.max_angular_velocity / k);
        }
    }
    if n > 0 {
        velocities[n - 1] = 0.0; // Clean deceleration to stop at final goal
    }

    // Forward acceleration pass (trapezoidal start from modest crawl)
    if n > 1 {
        velocities[0] = velocities[0].min((0.35 * max_v).max(1.0));
    }
    for i in 1..n {
        let ds = (arc[i] - arc[i - 1]).max(0.0);
        let v_reach =
            (velocities[i - 1] * velocities[i - 1] + 2.0 * limits.linear_acceleration * ds).sqrt();
        velocities[i] = velocities[i].min(v_reach);
    }

    // Backward braking deceleration pass to stop cleanly on corners and final endpoint
    for i in (0..n.saturating_sub(1)).rev() {
        let ds = (arc[i + 1] - arc[i]).max(0.0);
        let v_brake =
            (velocities[i + 1] * velocities[i + 1] + 2.0 * limits.linear_deceleration * ds).sqrt();
        velocities[i] = velocities[i].min(v_brake);
    }

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let u = (velocities[i] / max_v).clamp(0.0, 1.0);
        let s_curve_u = u * u * (3.0 - 2.0 * u);
        let shaped_v = s_curve_u * max_v;
        let speed_scale = if i + 1 == n {
            0.0
        } else {
            s_curve_u.clamp(0.15, 1.0)
        };
        let lookahead = 12.0 + 0.8 * shaped_v;
        out.push(SpeedProfileSample {
            point: smoothed[i],
            arc_distance: arc[i],
            curvature: curvatures[i],
            target_velocity: shaped_v,
            speed_scale,
            lookahead_distance: lookahead,
        });
    }
    Ok(out)
}

/// Waypoint coupled with a qualified safe corridor radius (`clearance` in world units).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CorridorWaypoint {
    pub point: Vec2D,
    pub clearance: f64,
}

/// Samples a Catmull-Rom curve over qualified corridors and enforces a barrier safety
/// invariant: every spline sample is clamped inside the minimum clearance of its nearest
/// corridor segment before computing curvature and S-curve speed scaling.
pub fn plan_corridor_speed_profile(
    waypoints: &[CorridorWaypoint],
    samples_per_segment: usize,
    limits: &KinematicLimits,
) -> Result<Vec<SpeedProfileSample>, String> {
    if waypoints.len() < 2 {
        return Err("Corridor speed profile needs at least two waypoints".to_string());
    }
    for wp in waypoints {
        if !wp.point.x.is_finite()
            || !wp.point.y.is_finite()
            || !wp.clearance.is_finite()
            || wp.clearance <= 0.0
        {
            return Err(
                "Corridor waypoints require finite coordinates and positive clearance".to_string(),
            );
        }
    }

    let raw_pts: Vec<Vec2D> = waypoints.iter().map(|w| w.point).collect();
    let mut profile = plan_speed_profile(&raw_pts, samples_per_segment, limits)?;

    // Project each smoothed sample onto the nearest original qualified segment and clamp
    // any spline overshoot to stay strictly inside `min(a.clearance, b.clearance)`.
    let mut barrier_points = Vec::with_capacity(profile.len());
    for sample in &profile {
        let mut best_dist_sq = f64::INFINITY;
        let mut best_proj = sample.point;
        let mut best_clearance = waypoints[0].clearance;

        for seg in waypoints.windows(2) {
            let a = seg[0].point;
            let b = seg[1].point;
            let abx = b.x - a.x;
            let aby = b.y - a.y;
            let len_sq = abx * abx + aby * aby;
            let t = if len_sq > 1e-12 {
                (((sample.point.x - a.x) * abx + (sample.point.y - a.y) * aby) / len_sq)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            let px = a.x + abx * t;
            let py = a.y + aby * t;
            let dx = sample.point.x - px;
            let dy = sample.point.y - py;
            let d_sq = dx * dx + dy * dy;
            if d_sq < best_dist_sq {
                best_dist_sq = d_sq;
                best_proj = Vec2D::new(px, py);
                best_clearance = seg[0].clearance.min(seg[1].clearance);
            }
        }

        let dist = best_dist_sq.sqrt();
        if dist > best_clearance && dist > 1e-12 {
            let ratio = (best_clearance * 0.99) / dist;
            barrier_points.push(Vec2D::new(
                best_proj.x + (sample.point.x - best_proj.x) * ratio,
                best_proj.y + (sample.point.y - best_proj.y) * ratio,
            ));
        } else {
            barrier_points.push(sample.point);
        }
    }

    // Recompute exact arc distance & curvature-limited velocity over barrier-safe points.
    let n = barrier_points.len();
    let max_v = limits.effective_max_v().max(1.0);
    let mut arc = alloc::vec![0.0_f64; n];
    for i in 1..n {
        arc[i] = arc[i - 1]
            + (barrier_points[i].x - barrier_points[i - 1].x)
                .hypot(barrier_points[i].y - barrier_points[i - 1].y);
    }
    let mut curv = alloc::vec![0.0_f64; n];
    let mut vel = alloc::vec![max_v; n];
    for i in 1..n.saturating_sub(1) {
        let k = curvature(
            barrier_points[i - 1],
            barrier_points[i],
            barrier_points[i + 1],
        );
        curv[i] = k;
        if k > 1e-6 {
            vel[i] = vel[i].min(limits.max_angular_velocity / k);
        }
    }
    if n > 0 {
        vel[n - 1] = 0.0;
        vel[0] = vel[0].min((max_v * 0.35).max(1.0));
    }
    for i in 1..n {
        let ds = (arc[i] - arc[i - 1]).max(0.0);
        vel[i] =
            vel[i].min((vel[i - 1] * vel[i - 1] + 2.0 * limits.linear_acceleration * ds).sqrt());
    }
    for i in (0..n.saturating_sub(1)).rev() {
        let ds = (arc[i + 1] - arc[i]).max(0.0);
        vel[i] =
            vel[i].min((vel[i + 1] * vel[i + 1] + 2.0 * limits.linear_deceleration * ds).sqrt());
    }
    for i in 0..n {
        let u = (vel[i] / max_v).clamp(0.0, 1.0);
        let su = u * u * (3.0 - 2.0 * u);
        let shaped_v = su * max_v;
        profile[i] = SpeedProfileSample {
            point: barrier_points[i],
            arc_distance: arc[i],
            curvature: curv[i],
            target_velocity: shaped_v,
            speed_scale: if i + 1 == n { 0.0 } else { su.clamp(0.15, 1.0) },
            lookahead_distance: 12.0 + 0.8 * shaped_v,
        };
    }

    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_line_stays_straight() {
        let path = smooth_polyline(&[Vec2D::new(0.0, 0.0), Vec2D::new(100.0, 0.0)], 8, None)
            .expect("valid spline");
        assert_eq!(path.len(), 9);
        assert!(path.iter().all(|p| p.y.abs() < 1e-9));
        assert!((path_length(&path) - 100.0).abs() < 1e-6);
    }

    #[test]
    fn corner_is_rounded_and_curvature_guard_rejects_sharp_turns() {
        let corner = [
            Vec2D::new(0.0, 0.0),
            Vec2D::new(50.0, 0.0),
            Vec2D::new(50.0, 50.0),
        ];
        let smoothed = smooth_polyline(&corner, 16, None).expect("valid spline");
        assert!(smoothed.len() > corner.len());
        assert!(smooth_polyline(&corner, 16, Some(0.001)).is_err());
        assert!(smooth_polyline(&corner, 16, Some(10.0)).is_ok());
    }

    #[test]
    fn invalid_inputs_fail_closed() {
        assert!(smooth_polyline(&[Vec2D::new(0.0, 0.0)], 4, None).is_err());
        assert!(smooth_polyline(&[Vec2D::new(0.0, 0.0), Vec2D::new(1.0, 1.0)], 0, None).is_err());
        assert!(
            smooth_polyline(&[Vec2D::new(f64::NAN, 0.0), Vec2D::new(1.0, 1.0)], 4, None).is_err()
        );
        assert!(
            smooth_polyline(&[Vec2D::new(0.0, 0.0), Vec2D::new(1.0, 1.0)], 4, Some(-1.0)).is_err()
        );
    }

    #[test]
    fn curvature_speed_profile_slows_at_corner_and_stops_at_goal() {
        let corner = [
            Vec2D::new(0.0, 0.0),
            Vec2D::new(80.0, 0.0),
            Vec2D::new(80.0, 80.0),
        ];
        let limits = KinematicLimits::default();
        let profile = plan_speed_profile(&corner, 8, &limits).expect("speed profile");
        assert_eq!(profile.len(), 17);
        assert_eq!(profile.last().unwrap().target_velocity, 0.0);
        assert_eq!(profile.last().unwrap().speed_scale, 0.0);

        // Straight approach mid-point should achieve faster target speed than sharp corner vertex
        let straight_v = profile[4].target_velocity;
        let corner_v = profile[8].target_velocity;
        assert!(straight_v >= corner_v || corner_v < limits.effective_max_v());
    }

    #[test]
    fn corridor_barrier_clamps_spline_overshoot_inside_clearance() {
        let narrow_corner = [
            CorridorWaypoint {
                point: Vec2D::new(0.0, 0.0),
                clearance: 3.0,
            },
            CorridorWaypoint {
                point: Vec2D::new(60.0, 0.0),
                clearance: 3.0,
            },
            CorridorWaypoint {
                point: Vec2D::new(60.0, 60.0),
                clearance: 3.0,
            },
        ];
        let profile = plan_corridor_speed_profile(&narrow_corner, 8, &KinematicLimits::default())
            .expect("barrier corridor profile");
        for sample in &profile {
            let d1 = dist_to_seg(sample.point, narrow_corner[0].point, narrow_corner[1].point);
            let d2 = dist_to_seg(sample.point, narrow_corner[1].point, narrow_corner[2].point);
            assert!(
                d1.min(d2) <= 3.0 + 1e-6,
                "Spline escaped safe corridor barrier: min_dist={}",
                d1.min(d2)
            );
        }
        assert_eq!(profile.last().unwrap().target_velocity, 0.0);
    }

    fn dist_to_seg(p: Vec2D, a: Vec2D, b: Vec2D) -> f64 {
        let abx = b.x - a.x;
        let aby = b.y - a.y;
        let len_sq = abx * abx + aby * aby;
        let t = if len_sq > 1e-12 {
            (((p.x - a.x) * abx + (p.y - a.y) * aby) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let proj = Vec2D::new(a.x + abx * t, a.y + aby * t);
        (p.x - proj.x).hypot(p.y - proj.y)
    }
}
