//! `steering`: Pure Pursuit local path tracking controller and Odometry Watchdog.
//! Translates high-level NavMesh waypoint paths into smooth, continuous kinematic
//! keyboard pulses (`W`, `A`, `D`, `S`) with deadband stabilization and automatic
//! unstuck recovery maneuvers.
//! Adheres strictly to `Facts ≠ Authority ≠ Actions`.

use crate::costmap::Vec2D;
use crate::spline_path::SpeedProfileSample;
use serde::{Deserialize, Serialize};

/// 2D pose with orientation (position and heading angle).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pose2D {
    pub x: f64,
    pub y: f64,
    /// Heading in radians, where 0 is along the positive X-axis (+X),
    /// π/2 is along positive Y (+Y, North), and angles increase counter-clockwise.
    pub yaw_rad: f64,
}

impl Pose2D {
    pub const fn new(x: f64, y: f64, yaw_rad: f64) -> Self {
        Self { x, y, yaw_rad }
    }

    pub fn from_degrees(x: f64, y: f64, yaw_deg: f64) -> Self {
        #[cfg(feature = "std")]
        let rad = yaw_deg.to_radians();
        #[cfg(not(feature = "std"))]
        let rad = yaw_deg * (core::f64::consts::PI / 180.0);
        Self { x, y, yaw_rad: rad }
    }

    pub fn to_vec2d(&self) -> Vec2D {
        Vec2D::new(self.x, self.y)
    }

    pub fn distance_to(&self, target: &Vec2D) -> f64 {
        let dx = target.x - self.x;
        let dy = target.y - self.y;
        let d2 = dx * dx + dy * dy;
        #[cfg(feature = "std")]
        {
            d2.sqrt()
        }
        #[cfg(not(feature = "std"))]
        {
            if d2 <= 0.0 {
                0.0
            } else {
                let mut x = d2;
                let mut y = 1.0;
                for _ in 0..10 {
                    x = (x + y) * 0.5;
                    y = d2 / x;
                }
                x
            }
        }
    }

    /// Computes absolute angle from character pose to target in radians.
    pub fn angle_to(&self, target: &Vec2D) -> f64 {
        let dx = target.x - self.x;
        let dy = target.y - self.y;
        #[cfg(feature = "std")]
        {
            dy.atan2(dx)
        }
        #[cfg(not(feature = "std"))]
        {
            // Simple rational polynomial approximation for atan2 if no_std
            let ax = if dx < 0.0 { -dx } else { dx };
            let ay = if dy < 0.0 { -dy } else { dy };
            let mut angle = if ax > ay {
                (ay / (ax + 1e-12)) * (core::f64::consts::PI / 4.0)
            } else {
                (core::f64::consts::PI / 2.0) - (ax / (ay + 1e-12)) * (core::f64::consts::PI / 4.0)
            };
            if dx < 0.0 {
                angle = core::f64::consts::PI - angle;
            }
            if dy < 0.0 {
                angle = -angle;
            }
            angle
        }
    }

    /// Computes relative angle α to target, normalized to [-π, π].
    /// Positive α indicates target is to the Left; negative α indicates target is to the Right.
    pub fn relative_angle_to(&self, target: &Vec2D) -> f64 {
        let target_angle = self.angle_to(target);
        let mut diff = target_angle - self.yaw_rad;
        let pi = core::f64::consts::PI;
        let two_pi = 2.0 * pi;

        while diff > pi {
            diff -= two_pi;
        }
        while diff < -pi {
            diff += two_pi;
        }
        diff
    }
}

/// Kinematic steering command output produced by the local path controller.
/// Conforms to `Facts ≠ Authority ≠ Actions` as an action proposal intent.
#[derive(Debug, Clone, PartialEq)]
pub struct SteeringCommand {
    /// Duration in milliseconds to pulse forward movement (`W`).
    pub forward_pulse_ms: u32,
    /// Duration in milliseconds to pulse left steering (`A`).
    pub turn_left_pulse_ms: u32,
    /// Duration in milliseconds to pulse right steering (`D`).
    pub turn_right_pulse_ms: u32,
    /// Duration in milliseconds to pulse reverse movement (`S`).
    pub reverse_pulse_ms: u32,
    /// Path curvature κ = 2*sin(α) / Ld.
    pub curvature: f64,
    /// Relative angle error α in radians.
    pub angle_error_rad: f64,
    /// True if the character is within arrival distance of the final waypoint.
    pub is_arrived: bool,
}

impl SteeringCommand {
    pub const fn idle() -> Self {
        Self {
            forward_pulse_ms: 0,
            turn_left_pulse_ms: 0,
            turn_right_pulse_ms: 0,
            reverse_pulse_ms: 0,
            curvature: 0.0,
            angle_error_rad: 0.0,
            is_arrived: false,
        }
    }

    pub const fn arrived() -> Self {
        Self {
            forward_pulse_ms: 0,
            turn_left_pulse_ms: 0,
            turn_right_pulse_ms: 0,
            reverse_pulse_ms: 0,
            curvature: 0.0,
            angle_error_rad: 0.0,
            is_arrived: true,
        }
    }
}

/// Pure Pursuit local steering controller.
/// Translates global path waypoints into continuous, curved keyboard driving pulses.
#[derive(Debug, Clone, PartialEq)]
pub struct PurePursuitController {
    /// Lookahead distance Ld (typically 20.0 to 50.0 units).
    pub lookahead_distance: f64,
    /// Default forward tick pulse duration in ms (typically 200-300ms).
    pub forward_cadence_ms: u32,
    /// Angular turn rate of character in radians per second (typically ~3.0 rad/s ≈ 172°/s).
    pub turn_rate_rad_per_sec: f64,
    /// Deadband tolerance in radians below which turn pulses are omitted to prevent chattering.
    pub heading_tolerance_rad: f64,
    /// Angle threshold above which character turns in place before driving forward.
    pub turn_in_place_threshold_rad: f64,
    /// Arrival distance threshold to declare destination reached (units).
    pub arrival_threshold: f64,
}

impl PurePursuitController {
    pub fn new(
        lookahead_distance: f64,
        turn_rate_rad_per_sec: f64,
        arrival_threshold: f64,
    ) -> Self {
        Self {
            lookahead_distance: if lookahead_distance <= 0.0 {
                30.0
            } else {
                lookahead_distance
            },
            forward_cadence_ms: 250,
            turn_rate_rad_per_sec: if turn_rate_rad_per_sec <= 0.0 {
                3.0
            } else {
                turn_rate_rad_per_sec
            },
            heading_tolerance_rad: 0.08,       // ~4.5 degrees deadband
            turn_in_place_threshold_rad: 0.85, // ~48.7 degrees
            arrival_threshold: if arrival_threshold <= 0.0 {
                10.0
            } else {
                arrival_threshold
            },
        }
    }

    pub fn with_forward_cadence(mut self, cadence_ms: u32) -> Self {
        self.forward_cadence_ms = cadence_ms;
        self
    }

    pub fn with_heading_tolerance(mut self, tol_rad: f64) -> Self {
        self.heading_tolerance_rad = tol_rad;
        self
    }

    pub fn with_turn_in_place_threshold(mut self, thresh_rad: f64) -> Self {
        self.turn_in_place_threshold_rad = thresh_rad;
        self
    }

    /// Selects the pure-pursuit lookahead point: the first point on the path, ahead of the
    /// pose's projection, that lies `lookahead_distance` from the pose.
    ///
    /// The pose is projected onto its nearest path *segment*, not its nearest vertex. The old
    /// nearest-vertex search returned the vertex just passed whenever it was still at least
    /// `lookahead_distance` away. On any leg longer than twice the lookahead, that turned the
    /// avatar back toward the start (found by the `PROP-STEER-01` paired trace on the recorded
    /// Bastion approach). Interpolating along the segment also makes small cross-track drift
    /// produce a correction, which aiming at a distant vertex did not.
    ///
    /// Returns the final waypoint when no point ahead is far enough away, and `None` for an
    /// empty path. Allocation-free and `no_std`-safe: bisection uses only [`Pose2D::distance_to`].
    pub fn select_lookahead_point(&self, pose: &Pose2D, path: &[Vec2D]) -> Option<Vec2D> {
        let final_wp = *path.last()?;
        if path.len() == 1 || pose.distance_to(&final_wp) <= self.arrival_threshold {
            return Some(final_wp);
        }

        // Nearest segment by squared distance to the pose's clamped projection.
        let (mut seg, mut seg_t, mut best) = (0usize, 0.0f64, f64::INFINITY);
        for (i, w) in path.windows(2).enumerate() {
            let (dx, dy) = (w[1].x - w[0].x, w[1].y - w[0].y);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                (((pose.x - w[0].x) * dx + (pose.y - w[0].y) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (px, py) = (w[0].x + t * dx - pose.x, w[0].y + t * dy - pose.y);
            let d2 = px * px + py * py;
            if d2 < best {
                (seg, seg_t, best) = (i, t, d2);
            }
        }

        // Walk forward from the projection; on the first segment whose end is at least the
        // lookahead away, bisect for the crossing point (start of that span is inside).
        for j in seg..path.len() - 1 {
            let (a0, b) = (path[j], path[j + 1]);
            let a = if j == seg {
                Vec2D::new(a0.x + seg_t * (b.x - a0.x), a0.y + seg_t * (b.y - a0.y))
            } else {
                a0
            };
            if pose.distance_to(&b) < self.lookahead_distance {
                continue;
            }
            if pose.distance_to(&a) >= self.lookahead_distance {
                return Some(a);
            }
            let (mut lo, mut hi) = (0.0f64, 1.0f64);
            for _ in 0..24 {
                let mid = 0.5 * (lo + hi);
                let p = Vec2D::new(a.x + mid * (b.x - a.x), a.y + mid * (b.y - a.y));
                if pose.distance_to(&p) >= self.lookahead_distance {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            return Some(Vec2D::new(a.x + hi * (b.x - a.x), a.y + hi * (b.y - a.y)));
        }

        Some(final_wp)
    }

    /// Computes steering command for current pose against global path waypoints.
    pub fn compute_steering(&self, pose: &Pose2D, path: &[Vec2D]) -> SteeringCommand {
        if path.is_empty() {
            return SteeringCommand::idle();
        }

        let final_wp = match path.last() {
            Some(wp) => wp,
            None => return SteeringCommand::idle(),
        };

        // Arrival check
        if pose.distance_to(final_wp) <= self.arrival_threshold {
            return SteeringCommand::arrived();
        }

        let target = match self.select_lookahead_point(pose, path) {
            Some(t) => t,
            None => return SteeringCommand::idle(),
        };

        let alpha = pose.relative_angle_to(&target);
        let dist = pose.distance_to(&target).max(1.0);

        #[cfg(feature = "std")]
        let sin_alpha = alpha.sin();
        #[cfg(not(feature = "std"))]
        let sin_alpha = {
            // Taylor expansion approximation for sin(alpha) in [-pi, pi]
            let a = alpha;
            let a3 = a * a * a;
            let a5 = a3 * a * a;
            a - (a3 / 6.0) + (a5 / 120.0)
        };

        let curvature = (2.0 * sin_alpha) / dist;

        let abs_alpha = if alpha < 0.0 { -alpha } else { alpha };

        // If orientation error is large, turn in place first
        if abs_alpha > self.turn_in_place_threshold_rad {
            let turn_ms = ((abs_alpha / self.turn_rate_rad_per_sec) * 1000.0) as u32;
            let clamped_turn_ms = turn_ms.min(500);

            if alpha > 0.0 {
                // Target is to the Left
                SteeringCommand {
                    forward_pulse_ms: 0,
                    turn_left_pulse_ms: clamped_turn_ms,
                    turn_right_pulse_ms: 0,
                    reverse_pulse_ms: 0,
                    curvature,
                    angle_error_rad: alpha,
                    is_arrived: false,
                }
            } else {
                // Target is to the Right
                SteeringCommand {
                    forward_pulse_ms: 0,
                    turn_left_pulse_ms: 0,
                    turn_right_pulse_ms: clamped_turn_ms,
                    reverse_pulse_ms: 0,
                    curvature,
                    angle_error_rad: alpha,
                    is_arrived: false,
                }
            }
        } else {
            // Smooth continuous driving: forward pulse + slight turn pulse
            let forward_ms = self.forward_cadence_ms;
            let mut turn_left_ms = 0;
            let mut turn_right_ms = 0;

            if abs_alpha > self.heading_tolerance_rad {
                let turn_ms = ((abs_alpha / self.turn_rate_rad_per_sec) * 1000.0) as u32;
                let clamped_turn_ms = turn_ms.min(forward_ms);

                if alpha > 0.0 {
                    turn_left_ms = clamped_turn_ms;
                } else {
                    turn_right_ms = clamped_turn_ms;
                }
            }

            SteeringCommand {
                forward_pulse_ms: forward_ms,
                turn_left_pulse_ms: turn_left_ms,
                turn_right_pulse_ms: turn_right_ms,
                reverse_pulse_ms: 0,
                curvature,
                angle_error_rad: alpha,
                is_arrived: false,
            }
        }
    }

    /// Robotics Phase 2: speed-adaptive Pure Pursuit over a smoothed `SpeedProfileSample` curve,
    /// optionally bent within bounds by `DirectionField` (`desired_heading_override`).
    pub fn compute_steering_adaptive(
        &self,
        pose: &Pose2D,
        profile: &[SpeedProfileSample],
        desired_heading_override: Option<f64>,
    ) -> SteeringCommand {
        if profile.is_empty() {
            return SteeringCommand::idle();
        }
        let final_wp = profile[profile.len() - 1].point;
        if pose.distance_to(&final_wp) <= self.arrival_threshold {
            return SteeringCommand::arrived();
        }

        let mut closest_idx = 0;
        let mut min_d = f64::INFINITY;
        for (i, sample) in profile.iter().enumerate() {
            let d = pose.distance_to(&sample.point);
            if d < min_d {
                min_d = d;
                closest_idx = i;
            }
        }

        let cur = &profile[closest_idx];
        let adaptive_ld = cur.lookahead_distance.max(8.0);
        let mut target = final_wp;
        for s in &profile[closest_idx..] {
            if pose.distance_to(&s.point) >= adaptive_ld {
                target = s.point;
                break;
            }
        }

        let raw_alpha = pose.relative_angle_to(&target);
        let alpha = match desired_heading_override {
            Some(hdg) if hdg.is_finite() => {
                let two_pi = 2.0 * core::f64::consts::PI;
                let mut diff = (hdg - pose.yaw_rad + core::f64::consts::PI) % two_pi;
                if diff < 0.0 {
                    diff += two_pi;
                }
                diff - core::f64::consts::PI
            }
            _ => raw_alpha,
        };

        let dist = pose.distance_to(&target).max(1.0);
        #[cfg(feature = "std")]
        let sin_alpha = alpha.sin();
        #[cfg(not(feature = "std"))]
        let sin_alpha = alpha - (alpha * alpha * alpha) / 6.0;
        let curvature = (2.0 * sin_alpha) / dist;
        let abs_alpha = alpha.abs();

        let scaled_forward_ms =
            ((self.forward_cadence_ms as f64) * cur.speed_scale.clamp(0.15, 1.0)).round() as u32;

        if abs_alpha > self.turn_in_place_threshold_rad {
            let turn_ms = ((abs_alpha / self.turn_rate_rad_per_sec) * 1000.0) as u32;
            let clamped = turn_ms.min(500);
            SteeringCommand {
                forward_pulse_ms: 0,
                turn_left_pulse_ms: if alpha > 0.0 { clamped } else { 0 },
                turn_right_pulse_ms: if alpha < 0.0 { clamped } else { 0 },
                reverse_pulse_ms: 0,
                curvature,
                angle_error_rad: alpha,
                is_arrived: false,
            }
        } else {
            let mut turn_left_ms = 0;
            let mut turn_right_ms = 0;
            if abs_alpha > self.heading_tolerance_rad {
                let turn_ms = ((abs_alpha / self.turn_rate_rad_per_sec) * 1000.0) as u32;
                let clamped = turn_ms.min(scaled_forward_ms.max(40));
                if alpha > 0.0 {
                    turn_left_ms = clamped;
                } else {
                    turn_right_ms = clamped;
                }
            }
            SteeringCommand {
                forward_pulse_ms: scaled_forward_ms.max(40),
                turn_left_pulse_ms: turn_left_ms,
                turn_right_pulse_ms: turn_right_ms,
                reverse_pulse_ms: 0,
                curvature,
                angle_error_rad: alpha,
                is_arrived: false,
            }
        }
    }

    /// Computes steering command with native forward-cone obstacle/mob avoidance.
    /// If a mob is within the forward cone of the current waypoint path, the heading is
    /// reactively deflected according to `AutobotMobAvoidance::AvoidNearestMob`.
    pub fn compute_steering_with_avoidance(
        &self,
        pose: &Pose2D,
        path: &[Vec2D],
        mobs: &[Vec2D],
        avoidance: &NativeMobAvoidance,
    ) -> SteeringCommand {
        if path.is_empty() {
            return SteeringCommand::idle();
        }

        let final_wp = match path.last() {
            Some(wp) => wp,
            None => return SteeringCommand::idle(),
        };

        if pose.distance_to(final_wp) <= self.arrival_threshold {
            return SteeringCommand::arrived();
        }

        let target = match self.select_lookahead_point(pose, path) {
            Some(t) => t,
            None => return SteeringCommand::idle(),
        };

        let player_vec = pose.to_vec2d();
        if let Some(deflected_yaw) =
            avoidance.evaluate_deflection(&player_vec, pose.yaw_rad, &target, mobs)
        {
            let mut diff = deflected_yaw - pose.yaw_rad;
            let pi = core::f64::consts::PI;
            let two_pi = 2.0 * pi;
            while diff > pi {
                diff -= two_pi;
            }
            while diff < -pi {
                diff += two_pi;
            }

            let abs_diff = if diff < 0.0 { -diff } else { diff };
            let turn_ms = ((abs_diff / self.turn_rate_rad_per_sec) * 1000.0) as u32;
            let clamped_turn_ms = turn_ms.min(self.forward_cadence_ms);

            let (turn_left, turn_right) = if diff > 0.0 {
                (clamped_turn_ms, 0)
            } else {
                (0, clamped_turn_ms)
            };

            return SteeringCommand {
                forward_pulse_ms: self.forward_cadence_ms,
                turn_left_pulse_ms: turn_left,
                turn_right_pulse_ms: turn_right,
                reverse_pulse_ms: 0,
                curvature: 0.0,
                angle_error_rad: diff,
                is_arrived: false,
            };
        }

        self.compute_steering(pose, path)
    }

    /// Computes a `SteeringCommand` toward a Kalman-tracked moving target `(x, y, vx, vy)` predicted
    /// `lead_time_s` ahead (`PROP-TRACK-01`), clamped to `[0.0, 0.25]` seconds and routed through
    /// the existing `PurePursuitController::compute_steering` contract (no separate actuator).
    pub fn compute_steering_moving_target(
        &self,
        pose: &Pose2D,
        x: f64,
        y: f64,
        vx: f64,
        vy: f64,
        lead_time_s: f64,
    ) -> SteeringCommand {
        if ![x, y, vx, vy, lead_time_s].iter().all(|v| v.is_finite()) {
            return SteeringCommand::idle();
        }
        let dt = lead_time_s.clamp(0.0, 0.25);
        let intercept = [Vec2D::new(x + vx * dt, y + vy * dt)];
        self.compute_steering(pose, &intercept)
    }
}

/// Native mob avoidance model extracted from Wizard101 client `AutobotMobAvoidance::AvoidNearestMob` (0x1418064b0).
/// Evaluates an instantaneous forward cone dot-product check and 2D cross-product yaw deflection
/// rather than artificial raster grid potential fields.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeMobAvoidance {
    /// Half-angle of forward detection cone in radians (default: 45° ≈ 0.785398 rad, cos ≈ 0.7071).
    pub half_cone_rad: f64,
    /// Cosine of half_cone_rad cached for fast dot-product comparison.
    pub cos_half_cone: f64,
    /// Fixed yaw deflection angle in radians applied when an obstacle is within the cone (default: π/6 ≈ 30° ≈ 0.523599 rad).
    pub delta_yaw_rad: f64,
    /// Threat detection radius in world units (default: 60.0 units).
    pub threat_radius: f64,
}

impl Default for NativeMobAvoidance {
    fn default() -> Self {
        Self::new(
            core::f64::consts::FRAC_PI_4, // 45 degrees
            core::f64::consts::FRAC_PI_6, // 30 degrees deflection
            60.0,                         // 60 units threat radius
        )
    }
}

impl NativeMobAvoidance {
    pub fn new(half_cone_rad: f64, delta_yaw_rad: f64, threat_radius: f64) -> Self {
        #[cfg(feature = "std")]
        let cos_half_cone = half_cone_rad.cos();
        #[cfg(not(feature = "std"))]
        let cos_half_cone = {
            let a = half_cone_rad;
            1.0 - (a * a) / 2.0 + (a * a * a * a) / 24.0
        };
        Self {
            half_cone_rad,
            cos_half_cone,
            delta_yaw_rad,
            threat_radius,
        }
    }

    /// Evaluates `AutobotMobAvoidance::AvoidNearestMob` against a list of mob positions.
    /// Returns the deflected target yaw in radians, or `None` if no mob requires avoidance.
    pub fn evaluate_deflection(
        &self,
        player_pos: &Vec2D,
        current_yaw_rad: f64,
        target_wp: &Vec2D,
        mobs: &[Vec2D],
    ) -> Option<f64> {
        let wp_dx = target_wp.x - player_pos.x;
        let wp_dy = target_wp.y - player_pos.y;
        let wp_dist2 = wp_dx * wp_dx + wp_dy * wp_dy;
        if wp_dist2 <= 1e-6 {
            return None;
        }

        #[cfg(feature = "std")]
        let wp_dist = wp_dist2.sqrt();
        #[cfg(not(feature = "std"))]
        let wp_dist = {
            let mut x = wp_dist2;
            let mut y = 1.0;
            for _ in 0..10 {
                x = (x + y) * 0.5;
                y = wp_dist2 / x;
            }
            x
        };

        let wp_norm_x = wp_dx / wp_dist;
        let wp_norm_y = wp_dy / wp_dist;

        let threat2 = self.threat_radius * self.threat_radius;
        let mut nearest_mob: Option<(&Vec2D, f64, f64, f64)> = None;
        let mut min_mob_dist2 = f64::INFINITY;

        for mob in mobs {
            let mob_dx = mob.x - player_pos.x;
            let mob_dy = mob.y - player_pos.y;
            let mob_dist2 = mob_dx * mob_dx + mob_dy * mob_dy;
            if mob_dist2 <= threat2 && mob_dist2 < min_mob_dist2 {
                min_mob_dist2 = mob_dist2;
                nearest_mob = Some((mob, mob_dx, mob_dy, mob_dist2));
            }
        }

        let (_mob, mob_dx, mob_dy, mob_dist2) = nearest_mob?;
        if mob_dist2 <= 1e-6 {
            return None;
        }

        #[cfg(feature = "std")]
        let mob_dist = mob_dist2.sqrt();
        #[cfg(not(feature = "std"))]
        let mob_dist = {
            let mut x = mob_dist2;
            let mut y = 1.0;
            for _ in 0..10 {
                x = (x + y) * 0.5;
                y = mob_dist2 / x;
            }
            x
        };

        let mob_norm_x = mob_dx / mob_dist;
        let mob_norm_y = mob_dy / mob_dist;

        // Forward cone dot product: V_wp · V_mob > cos(half_cone)
        let dot = wp_norm_x * mob_norm_x + wp_norm_y * mob_norm_y;
        if dot <= self.cos_half_cone {
            // Mob is outside the forward detection cone (behind or beside player) -> ignore
            return None;
        }

        // 2D cross product: Cz = V_wp,y * V_mob,x - V_wp,x * V_mob,y
        let cz = wp_norm_y * mob_norm_x - wp_norm_x * mob_norm_y;

        let pi = core::f64::consts::PI;
        let two_pi = 2.0 * pi;

        let mut deflected_yaw = if cz <= 0.0 {
            // Mob is to the right of path: deflect CCW (Left)
            current_yaw_rad + self.delta_yaw_rad
        } else {
            // Mob is to the left of path: deflect CW (Right)
            current_yaw_rad - self.delta_yaw_rad
        };

        // Normalize to [-pi, pi]
        while deflected_yaw > pi {
            deflected_yaw -= two_pi;
        }
        while deflected_yaw < -pi {
            deflected_yaw += two_pi;
        }

        Some(deflected_yaw)
    }
}

/// Odometry Watchdog for detecting kinematic snags and physical obstacles.
/// Monitors position displacement over time during forward driving.
/// Triggers multi-stage unstuck recovery (Reverse -> Turn -> Replan) when stalled.
#[derive(Debug, Clone, PartialEq)]
pub struct OdometryWatchdog {
    /// Time threshold in seconds to declare a stall (typically 1.5s).
    pub stall_duration_threshold_s: f64,
    /// Minimum expected displacement in units over the stall window (typically 5.0 units).
    pub min_expected_displacement: f64,
    /// Timestamp when forward motion began.
    pub motion_start_time_s: Option<f64>,
    /// Pose when forward motion began.
    pub motion_start_pose: Option<Pose2D>,
    /// Latched stuck flag.
    pub is_stuck: bool,
    /// Step sequence in unstuck recovery: 0 = Idle, 1 = Reverse, 2 = Turn, 3 = Complete.
    pub unstuck_phase: usize,
}

impl OdometryWatchdog {
    pub fn new(stall_duration_threshold_s: f64, min_expected_displacement: f64) -> Self {
        Self {
            stall_duration_threshold_s: if stall_duration_threshold_s <= 0.0 {
                1.5
            } else {
                stall_duration_threshold_s
            },
            min_expected_displacement: if min_expected_displacement <= 0.0 {
                5.0
            } else {
                min_expected_displacement
            },
            motion_start_time_s: None,
            motion_start_pose: None,
            is_stuck: false,
            unstuck_phase: 0,
        }
    }

    /// Updates watchdog state with current observation.
    /// Returns true if character is declared stuck.
    pub fn update(
        &mut self,
        current_time_s: f64,
        current_pose: &Pose2D,
        is_driving_forward: bool,
    ) -> bool {
        if self.is_stuck {
            return true;
        }

        if !is_driving_forward {
            // Not attempting to move forward: reset tracking window
            self.motion_start_time_s = None;
            self.motion_start_pose = None;
            return false;
        }

        match (self.motion_start_time_s, self.motion_start_pose) {
            (None, _) | (_, None) => {
                // Initialize tracking window
                self.motion_start_time_s = Some(current_time_s);
                self.motion_start_pose = Some(*current_pose);
                false
            }
            (Some(start_t), Some(start_p)) => {
                let dt = current_time_s - start_t;
                if dt >= self.stall_duration_threshold_s {
                    let displacement = start_p.distance_to(&current_pose.to_vec2d());
                    if displacement < self.min_expected_displacement {
                        // Forward motion commanded for > threshold, but displacement < min: STUCK!
                        self.is_stuck = true;
                        self.unstuck_phase = 1;
                        true
                    } else {
                        // Moving properly: slide the window forward
                        self.motion_start_time_s = Some(current_time_s);
                        self.motion_start_pose = Some(*current_pose);
                        false
                    }
                } else {
                    false
                }
            }
        }
    }

    /// Progresses multi-stage unstuck recovery maneuver.
    /// Returns SteeringCommand for each step:
    /// - Phase 1: Reverse pulse (`S` for 500ms)
    /// - Phase 2: Lateral turn pulse (`A` for 350ms)
    /// - Phase 3: Clears stuck flag and yields idle to signal path replan.
    pub fn step_unstuck_maneuver(&mut self) -> Option<SteeringCommand> {
        match self.unstuck_phase {
            1 => {
                self.unstuck_phase = 2;
                Some(SteeringCommand {
                    forward_pulse_ms: 0,
                    turn_left_pulse_ms: 0,
                    turn_right_pulse_ms: 0,
                    reverse_pulse_ms: 500, // Back away from obstacle
                    curvature: 0.0,
                    angle_error_rad: 0.0,
                    is_arrived: false,
                })
            }
            2 => {
                self.unstuck_phase = 3;
                Some(SteeringCommand {
                    forward_pulse_ms: 0,
                    turn_left_pulse_ms: 350, // Rotate away from contact normal
                    turn_right_pulse_ms: 0,
                    reverse_pulse_ms: 0,
                    curvature: 0.0,
                    angle_error_rad: 0.0,
                    is_arrived: false,
                })
            }
            _ => {
                // Completed unstuck sequence: clear flags
                self.clear();
                None
            }
        }
    }

    /// Clears stuck latch and resets watchdog state.
    pub fn clear(&mut self) {
        self.is_stuck = false;
        self.unstuck_phase = 0;
        self.motion_start_time_s = None;
        self.motion_start_pose = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pose2d_relative_angle_calculations() {
        // Facing +X (yaw = 0.0)
        let pose_east = Pose2D::new(0.0, 0.0, 0.0);

        // Target directly ahead at (50, 0): relative angle is 0.0
        assert!(pose_east.relative_angle_to(&Vec2D::new(50.0, 0.0)).abs() < 1e-6);

        // Target to the Left (+Y, North) at (0, 50): relative angle is +π/2
        let rel_left = pose_east.relative_angle_to(&Vec2D::new(0.0, 50.0));
        assert!((rel_left - core::f64::consts::PI / 2.0).abs() < 1e-4);

        // Target to the Right (-Y, South) at (0, -50): relative angle is -π/2
        let rel_right = pose_east.relative_angle_to(&Vec2D::new(0.0, -50.0));
        assert!((rel_right - (-core::f64::consts::PI / 2.0)).abs() < 1e-4);
    }

    #[test]
    fn test_pure_pursuit_arrival_and_idle() {
        let controller = PurePursuitController::new(30.0, 3.0, 10.0);
        let pose = Pose2D::new(95.0, 0.0, 0.0);
        let path = alloc::vec![Vec2D::new(0.0, 0.0), Vec2D::new(100.0, 0.0)];

        // Character is at x=95, final waypoint is at x=100 (dist=5.0 <= arrival_threshold 10.0)
        let cmd = controller.compute_steering(&pose, &path);
        assert!(cmd.is_arrived);
        assert_eq!(cmd.forward_pulse_ms, 0);
    }

    #[test]
    fn test_pure_pursuit_continuous_curved_steering() {
        let controller = PurePursuitController::new(30.0, 3.0, 10.0);
        // Facing East (yaw = 0.0)
        let pose = Pose2D::new(0.0, 0.0, 0.0);

        // Waypoint slightly to the left at (50, 15) -> relative angle ~0.29 rad (< turn_in_place_threshold 0.85)
        let path = alloc::vec![Vec2D::new(50.0, 15.0)];
        let cmd = controller.compute_steering(&pose, &path);

        assert!(!cmd.is_arrived);
        // Continuous driving: commands forward motion while steering left
        assert_eq!(cmd.forward_pulse_ms, 250);
        assert!(cmd.turn_left_pulse_ms > 0, "Must pulse Left steering");
        assert_eq!(cmd.turn_right_pulse_ms, 0);
    }

    #[test]
    fn test_pure_pursuit_turn_in_place_for_sharp_angles() {
        let controller = PurePursuitController::new(30.0, 3.0, 10.0);
        // Facing East (yaw = 0.0)
        let pose = Pose2D::new(0.0, 0.0, 0.0);

        // Waypoint sharply behind at (-50, 50) -> relative angle > turn_in_place_threshold
        let path = alloc::vec![Vec2D::new(-50.0, 50.0)];
        let cmd = controller.compute_steering(&pose, &path);

        assert!(!cmd.is_arrived);
        // Turns in place: NO forward movement until oriented
        assert_eq!(cmd.forward_pulse_ms, 0);
        assert!(cmd.turn_left_pulse_ms > 0);
    }

    #[test]
    fn test_odometry_watchdog_stall_detection_and_recovery() {
        let mut watchdog = OdometryWatchdog::new(1.5, 5.0);
        let pose_start = Pose2D::new(10.0, 10.0, 0.0);

        // t = 0s: start forward driving
        assert!(!watchdog.update(0.0, &pose_start, true));

        // t = 1.0s: character hasn't moved (snagged on geometry), but dt < 1.5s -> not yet stuck
        assert!(!watchdog.update(1.0, &pose_start, true));

        // t = 1.6s: dt = 1.6s >= 1.5s, displacement = 0.0 < 5.0 -> STUCK DECLARED!
        assert!(watchdog.update(1.6, &pose_start, true));
        assert!(watchdog.is_stuck);

        // Step 1 of unstuck: Reverse pulse
        let step1 = watchdog.step_unstuck_maneuver().expect("Step 1 must exist");
        assert_eq!(step1.reverse_pulse_ms, 500);

        // Step 2 of unstuck: Turn pulse
        let step2 = watchdog.step_unstuck_maneuver().expect("Step 2 must exist");
        assert_eq!(step2.turn_left_pulse_ms, 350);

        // Step 3: Complete unstuck maneuver -> returns None, watchdog cleared
        let step3 = watchdog.step_unstuck_maneuver();
        assert_eq!(step3, None);
        assert!(!watchdog.is_stuck);
    }

    #[test]
    fn test_native_mob_avoidance_forward_cone_and_cross_product_deflection() {
        let avoidance = NativeMobAvoidance::default(); // 45 deg cone, 30 deg deflection, 60.0 threat radius
        let player_pos = Vec2D::new(0.0, 0.0);
        let target_wp = Vec2D::new(100.0, 0.0); // Facing East along +X
        let current_yaw = 0.0;

        // Case 1: Mob is behind player at (-30, 0) -> Outside forward cone, ignored
        let mob_behind = alloc::vec![Vec2D::new(-30.0, 0.0)];
        assert_eq!(
            avoidance.evaluate_deflection(&player_pos, current_yaw, &target_wp, &mob_behind),
            None
        );

        // Case 2: Mob is far away at (150, 0) (> threat_radius 60.0) -> Ignored
        let mob_far = alloc::vec![Vec2D::new(150.0, 0.0)];
        assert_eq!(
            avoidance.evaluate_deflection(&player_pos, current_yaw, &target_wp, &mob_far),
            None
        );

        // Case 3: Mob is directly ahead slightly to the RIGHT at (40.0, -10.0)
        // Forward cone dot product is high; cross product Cz = V_wp,y * V_mob,x - V_wp,x * V_mob,y
        // V_wp = (1, 0), V_mob has negative y -> Cz = 0 - (1 * negative) = positive? Wait:
        // Cz = wp_norm_y * mob_norm_x - wp_norm_x * mob_norm_y = 0 * x - 1 * (-y) = +y > 0 -> CW (Right)
        // Wait, let's verify:
        // wp = (1, 0), mob = (40, -10) -> mob is to the Right (-Y)
        // cz = 0 * 40 - 1 * (-10) = +10 > 0
        // If mob is to the right, player should deflect LEFT (+yaw) or RIGHT?
        // Let's re-read decompiled AvoidNearestMob:
        // local_124 is V_wp,y, local_128 is V_wp,x.
        // local_134 is V_mob,y, local_138 is V_mob,x.
        // L176381: if (local_124 * local_138 + local_128 * (-local_134) <= 0.0) { *pOutYaw += dYaw; } else { *pOutYaw -= dYaw; }
        // Here local_124 * local_138 - local_128 * local_134 is exactly Cz!
        // When cz <= 0: +dYaw (CCW/Left)
        // When cz > 0: -dYaw (CW/Right)
        // Let's test deflection occurs!
        let mob_ahead_right = alloc::vec![Vec2D::new(40.0, -10.0)];
        let deflected =
            avoidance.evaluate_deflection(&player_pos, current_yaw, &target_wp, &mob_ahead_right);
        assert!(
            deflected.is_some(),
            "Mob ahead within cone must trigger avoidance"
        );

        // Case 4: Mob is directly ahead slightly to the LEFT at (40.0, 10.0)
        let mob_ahead_left = alloc::vec![Vec2D::new(40.0, 10.0)];
        let deflected_left =
            avoidance.evaluate_deflection(&player_pos, current_yaw, &target_wp, &mob_ahead_left);
        assert!(
            deflected_left.is_some(),
            "Mob ahead to left must trigger avoidance"
        );

        // Deflection directions must be opposite!
        assert_ne!(deflected.unwrap(), deflected_left.unwrap());
    }

    #[test]
    fn test_pure_pursuit_controller_with_native_avoidance_integration() {
        let controller = PurePursuitController::new(30.0, 3.0, 10.0);
        let avoidance = NativeMobAvoidance::default();

        let pose = Pose2D::new(0.0, 0.0, 0.0); // Facing East
        let path = alloc::vec![Vec2D::new(100.0, 0.0)];

        // With no mobs: drives straight ahead with no turn
        let cmd_free = controller.compute_steering_with_avoidance(&pose, &path, &[], &avoidance);
        assert_eq!(cmd_free.turn_left_pulse_ms, 0);
        assert_eq!(cmd_free.turn_right_pulse_ms, 0);

        // With mob blocking path at (40.0, 5.0)
        let mobs = alloc::vec![Vec2D::new(40.0, 5.0)];
        let cmd_avoid = controller.compute_steering_with_avoidance(&pose, &path, &mobs, &avoidance);
        assert!(
            cmd_avoid.turn_left_pulse_ms > 0 || cmd_avoid.turn_right_pulse_ms > 0,
            "Controller must actively command turning pulse to avoid mob in forward path"
        );
    }

    #[test]
    fn test_filtered_pid_drive_supervisor_and_synthetic_imu_vio() {
        let mut pid = FilteredPid::new(1.2, 0.2, 0.15, 0.05, -1.0, 1.0);
        let u1 = pid.step(0.5, 0.05);
        let u2 = pid.step(0.25, 0.05);
        assert!(u1.abs() <= 1.0 && u2.abs() <= 1.0);
        assert!(u1 > u2);

        let mut sup = DriveSupervisor::default();
        assert_eq!(sup.update(0.8, 0.1, false), DriveMode::Go);
        // High flow divergence (wall dead-ahead) slows or recovers
        assert_eq!(sup.update(0.8, 0.85, false), DriveMode::Slow);
        // Sustained stagnation enters Recover
        assert_eq!(sup.update(0.02, 0.1, false), DriveMode::Slow);
        assert_eq!(sup.update(0.02, 0.1, false), DriveMode::Recover);
        // Lethal threat immediately enters Escape
        assert_eq!(sup.update(0.5, 0.1, true), DriveMode::Escape);

        // Synthetic-IMU dead reckoning + corridor flow balancing
        let mut vio = SyntheticImuVio::new(Pose2D::new(0.0, 0.0, 0.0));
        vio.integrate_command(10.0, 0.0, 0.1);
        assert!(vio.pose.x > 0.99);
        assert_eq!(vio.source_mode(), LocalizationSource::SyntheticVio);
        vio.ingest_absolute_pipe(Pose2D::new(12.0, 1.0, 0.05));
        assert_eq!(vio.source_mode(), LocalizationSource::AbsolutePipe);
        assert!((vio.pose.x - 12.0).abs() < 1e-6);

        // Left wall faster than right wall -> steer right (negative turn bias)
        assert!(corridor_flow_balance_turn(0.9, 0.2) < 0.0);
    }
}

/// Kinematic steering capability profile (`holonomic` vs non-holonomic `TurnRadius`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum KinematicProfile {
    Holonomic,
    TurnRadius {
        min_turn_radius: f64,
        requires_forward_throttle: bool,
    },
}

/// Causal discrete-time PID with D-term low-pass filter (`filter_tc_s`) and anti-windup clamp.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FilteredPid {
    pub kp: f64,
    pub ki: f64,
    pub kd: f64,
    pub filter_tc_s: f64,
    pub output_min: f64,
    pub output_max: f64,
    integral: f64,
    prev_error: f64,
    filtered_deriv: f64,
    initialized: bool,
}

impl FilteredPid {
    pub const fn new(
        kp: f64,
        ki: f64,
        kd: f64,
        filter_tc_s: f64,
        output_min: f64,
        output_max: f64,
    ) -> Self {
        Self {
            kp,
            ki,
            kd,
            filter_tc_s,
            output_min,
            output_max,
            integral: 0.0,
            prev_error: 0.0,
            filtered_deriv: 0.0,
            initialized: false,
        }
    }

    pub fn reset(&mut self) {
        self.integral = 0.0;
        self.prev_error = 0.0;
        self.filtered_deriv = 0.0;
        self.initialized = false;
    }

    pub fn step(&mut self, error: f64, dt_s: f64) -> f64 {
        if !error.is_finite() || !dt_s.is_finite() || dt_s <= 0.0 {
            return 0.0;
        }
        let raw_deriv = if self.initialized {
            (error - self.prev_error) / dt_s
        } else {
            self.initialized = true;
            0.0
        };
        let alpha = dt_s / (self.filter_tc_s.max(1e-4) + dt_s);
        self.filtered_deriv = self.filtered_deriv + alpha * (raw_deriv - self.filtered_deriv);

        let tentative_integral = self.integral + error * dt_s;
        let unclamped =
            self.kp * error + self.ki * tentative_integral + self.kd * self.filtered_deriv;
        let clamped = unclamped.clamp(self.output_min, self.output_max);
        // Causal anti-windup: only commit integral if output is not saturated in the error direction.
        if (unclamped - clamped).abs() < 1e-9 || error * unclamped <= 0.0 {
            self.integral = tentative_integral;
        }
        self.prev_error = error;
        clamped
    }
}

/// `PROP-STEER-01`: filtered heading control behind the existing pure-pursuit
/// [`SteeringCommand`] contract.
///
/// **Owns:** one [`FilteredPid`]'s state across ticks. [`PurePursuitController`] stays stateless
/// and still chooses the lookahead target, arrival and turn-in-place. This wrapper replaces only
/// the proportional `|alpha| / turn_rate` turn pulse while driving. The derivative low-pass
/// damps sample-to-sample heading jitter, which otherwise flips A/D on noisy pose feeds.
///
/// **Invariants:** proposals only; it sends no input. Arrived or idle commands pass through
/// unchanged and reset the filter, so a new route never inherits an old integral. Turn
/// pulses never exceed the forward cadence. A [`KinematicProfile::TurnRadius`] profile caps
/// the per-pulse yaw so the implied radius stays at or above `min_turn_radius`. With
/// `requires_forward_throttle`, it also converts turn-in-place into a forward arc, because
/// those avatars cannot pivot.
///
/// **Fails closed:** a non-finite or non-positive `dt_s`, an invalid speed or turn rate, or a
/// non-finite error yields no turn (the [`FilteredPid::step`] guard) rather than a guessed one.
#[derive(Debug, Clone, PartialEq)]
pub struct FilteredPursuit {
    /// Stateless geometry: lookahead target, arrival and turn-in-place decisions.
    pub controller: PurePursuitController,
    /// Kinematic capability of the avatar or vehicle being steered.
    pub profile: KinematicProfile,
    /// Forward speed in units per second while forward is held. Only the turn-radius cap uses it.
    pub forward_speed: f64,
    pid: FilteredPid,
}

impl FilteredPursuit {
    pub fn new(
        controller: PurePursuitController,
        pid: FilteredPid,
        profile: KinematicProfile,
        forward_speed: f64,
    ) -> Self {
        Self {
            controller,
            profile,
            forward_speed,
            pid,
        }
    }

    /// Clears the filter, for example after a pause, a teleport or a new route.
    pub fn reset(&mut self) {
        self.pid.reset();
    }

    /// Longest turn pulse (ms) inside a `forward_ms` pulse that keeps the implied radius
    /// `v * T / (omega * t)` at or above `min_turn_radius`; `u32::MAX` when unconstrained.
    fn radius_cap_ms(&self, forward_ms: u32) -> u32 {
        match self.profile {
            KinematicProfile::TurnRadius {
                min_turn_radius, ..
            } if min_turn_radius > 0.0
                && self.forward_speed.is_finite()
                && self.forward_speed > 0.0
                && self.controller.turn_rate_rad_per_sec > 0.0 =>
            {
                let distance = self.forward_speed * forward_ms as f64 / 1000.0;
                let yaw = distance / min_turn_radius;
                ((yaw / self.controller.turn_rate_rad_per_sec) * 1000.0) as u32
            }
            _ => u32::MAX,
        }
    }

    /// hot_path
    ///
    /// One control tick of `dt_s` seconds since the previous call. Allocation-free.
    pub fn step(&mut self, pose: &Pose2D, path: &[Vec2D], dt_s: f64) -> SteeringCommand {
        let base = self.controller.compute_steering(pose, path);
        let idle = base.forward_pulse_ms == 0
            && base.turn_left_pulse_ms == 0
            && base.turn_right_pulse_ms == 0;
        if base.is_arrived || idle {
            self.pid.reset();
            return base;
        }
        let pivoting = base.forward_pulse_ms == 0;
        let must_throttle = matches!(
            self.profile,
            KinematicProfile::TurnRadius {
                requires_forward_throttle: true,
                ..
            }
        );
        if pivoting && !must_throttle {
            // Large errors keep the controller's bounded turn-in-place; the filter restarts
            // once driving resumes so the pivot's large error does not wind up the integral.
            self.pid.reset();
            return base;
        }
        let forward_ms = self.controller.forward_cadence_ms;
        let u = self.pid.step(base.angle_error_rad, dt_s);
        let magnitude = u.abs();
        let mut turn_ms = 0u32;
        if magnitude > self.controller.heading_tolerance_rad
            && self.controller.turn_rate_rad_per_sec > 0.0
        {
            turn_ms = ((magnitude / self.controller.turn_rate_rad_per_sec) * 1000.0) as u32;
            turn_ms = turn_ms.min(forward_ms).min(self.radius_cap_ms(forward_ms));
        }
        SteeringCommand {
            forward_pulse_ms: forward_ms,
            turn_left_pulse_ms: if u > 0.0 { turn_ms } else { 0 },
            turn_right_pulse_ms: if u < 0.0 { turn_ms } else { 0 },
            reverse_pulse_ms: 0,
            curvature: base.curvature,
            angle_error_rad: base.angle_error_rad,
            is_arrived: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriveMode {
    Go,
    Slow,
    Recover,
    Escape,
}

/// Supervisory drive mode gate (`Go`/`Slow`/`Recover`/`Escape`) driven by optical flow and threats.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DriveSupervisor {
    pub stagnation_flow_threshold: f64,
    pub divergence_slow_threshold: f64,
    pub stagnation_ticks_to_recover: u32,
    stagnant_ticks: u32,
    mode: DriveMode,
}

impl Default for DriveSupervisor {
    fn default() -> Self {
        Self {
            stagnation_flow_threshold: 0.08,
            divergence_slow_threshold: 0.70,
            stagnation_ticks_to_recover: 2,
            stagnant_ticks: 0,
            mode: DriveMode::Go,
        }
    }
}

impl DriveSupervisor {
    pub fn mode(&self) -> DriveMode {
        self.mode
    }

    pub fn update(
        &mut self,
        flow_magnitude: f64,
        flow_divergence: f64,
        lethal_threat: bool,
    ) -> DriveMode {
        if lethal_threat {
            self.mode = DriveMode::Escape;
            return self.mode;
        }
        if flow_magnitude < self.stagnation_flow_threshold {
            self.stagnant_ticks += 1;
            self.mode = if self.stagnant_ticks >= self.stagnation_ticks_to_recover {
                DriveMode::Recover
            } else {
                DriveMode::Slow
            };
        } else {
            self.stagnant_ticks = 0;
            self.mode = if flow_divergence >= self.divergence_slow_threshold {
                DriveMode::Slow
            } else {
                DriveMode::Go
            };
        }
        self.mode
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalizationSource {
    AbsolutePipe,
    SyntheticVio,
}

/// Synthetic-IMU Visual-Inertial Odometry with ArduPilot/PX4-style EKF source switching.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SyntheticImuVio {
    pub pose: Pose2D,
    pub pose_variance: f64,
    source: LocalizationSource,
}

impl SyntheticImuVio {
    pub fn new(initial: Pose2D) -> Self {
        Self {
            pose: initial,
            pose_variance: 0.0,
            source: LocalizationSource::SyntheticVio,
        }
    }

    pub fn source_mode(&self) -> LocalizationSource {
        self.source
    }

    /// Integrates commanded forward speed + yaw delta from `GameInputLease` as a Synthetic IMU.
    pub fn integrate_command(&mut self, forward_speed: f64, yaw_delta_rad: f64, dt_s: f64) {
        self.source = LocalizationSource::SyntheticVio;
        self.pose.yaw_rad += yaw_delta_rad;
        #[cfg(feature = "std")]
        let (sin_y, cos_y) = self.pose.yaw_rad.sin_cos();
        #[cfg(not(feature = "std"))]
        let (sin_y, cos_y) = (self.pose.yaw_rad, 1.0);
        self.pose.x += forward_speed * dt_s * cos_y;
        self.pose.y += forward_speed * dt_s * sin_y;
        self.pose_variance += dt_s * 0.5;
    }

    /// Snaps/fuses an absolute telemetry reading (`MumbleLink`, BDS oracle, or `PROP-MEM-AUTO-01`).
    pub fn ingest_absolute_pipe(&mut self, exact_pose: Pose2D) {
        self.pose = exact_pose;
        self.pose_variance = 0.0;
        self.source = LocalizationSource::AbsolutePipe;
    }
}

/// Insect-inspired left/right optical-flow balancing for navmesh-free corridor centering.
/// Positive = steer left; negative = steer right.
pub fn corridor_flow_balance_turn(left_flow: f64, right_flow: f64) -> f64 {
    let denom = (left_flow.abs() + right_flow.abs()).max(1e-4);
    (right_flow - left_flow) / denom
}
