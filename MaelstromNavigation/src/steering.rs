//! One bounded pure-pursuit steering contract with a shared corridor speed clamp.

use crate::geometry::{Route, Waypoint};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose2D {
    pub x: f64,
    pub y: f64,
    pub yaw_rad: f64,
    pub speed: f64,
}

impl Pose2D {
    pub fn valid(&self) -> bool {
        [self.x, self.y, self.yaw_rad, self.speed]
            .iter()
            .all(|v| v.is_finite())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SteeringCommand {
    pub forward: f64,
    pub turn: f64,
    pub speed: f64,
}

/// Candidate moving-target kinematics `(x, y, vx, vy)` supplied by a Kalman/ByteTrack observer
/// (`PROP-TRACK-01`). Feeds existing `PurePursuit` / `SteeringCommand` with no separate actuator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovingTargetState {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub confidence: f64,
}

/// Maximum forward lead extrapolation (`0.25 s`, ~15 frames at 60 Hz) permitted when steering
/// toward a moving target so caller bugs cannot project unbounded target coordinates.
pub const MAX_MOVING_TARGET_LEAD_S: f64 = 0.25;

impl MovingTargetState {
    pub fn valid(&self) -> bool {
        [self.x, self.y, self.vx, self.vy, self.confidence]
            .iter()
            .all(|v| v.is_finite())
            && (0.0..=1.0).contains(&self.confidence)
    }

    /// Extrapolates target `(x, y)` forward by `lead_time_s` (clamped to `[0.0, MAX_MOVING_TARGET_LEAD_S]`).
    pub fn predict_waypoint(
        &self,
        lead_time_s: f64,
        clearance: f64,
    ) -> Result<Waypoint, &'static str> {
        if !self.valid() || !lead_time_s.is_finite() || !clearance.is_finite() || clearance < 0.0 {
            return Err("invalid moving target state");
        }
        let dt = lead_time_s.clamp(0.0, MAX_MOVING_TARGET_LEAD_S);
        Ok(Waypoint {
            x: self.x + self.vx * dt,
            y: self.y + self.vy * dt,
            z: 0.0,
            clearance,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PurePursuit {
    pub lookahead: f64,
    pub max_speed: f64,
    pub arrival_radius: f64,
}

impl Default for PurePursuit {
    fn default() -> Self {
        Self {
            lookahead: 90.0,
            max_speed: 100.0,
            arrival_radius: 12.0,
        }
    }
}

fn wrap(angle: f64) -> f64 {
    if !angle.is_finite() {
        return 0.0;
    }
    let tau = 2.0 * std::f64::consts::PI;
    (angle + std::f64::consts::PI).rem_euclid(tau) - std::f64::consts::PI
}

impl PurePursuit {
    /// One pure-pursuit step over a candidate route. No input is sent and no arrival is claimed.
    pub fn update(&self, pose: Pose2D, route: &Route) -> Result<SteeringCommand, &'static str> {
        if !pose.valid()
            || self.lookahead <= 0.0
            || self.max_speed <= 0.0
            || self.arrival_radius < 0.0
        {
            return Err("invalid steering inputs");
        }
        route.validate()?;
        let here = Waypoint::new(pose.x, pose.y);
        let Some((index, _)) = route
            .waypoints
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.distance_2d(&here).total_cmp(&b.distance_2d(&here)))
        else {
            return Err("route has no waypoints");
        };
        let target = route
            .waypoints
            .iter()
            .skip(index)
            .find(|waypoint| waypoint.distance_2d(&here) >= self.lookahead)
            .or_else(|| {
                route
                    .waypoints
                    .iter()
                    .skip(index)
                    .rfind(|waypoint| waypoint.distance_2d(&here) >= self.arrival_radius)
            })
            .copied();
        let Some(target) = target else {
            return Ok(SteeringCommand {
                forward: 0.0,
                turn: 0.0,
                speed: 0.0,
            });
        };
        let desired = (target.y - pose.y).atan2(target.x - pose.x);
        let turn = wrap(desired - pose.yaw_rad).clamp(-1.0, 1.0);
        let distance = here.distance_2d(&target);
        let corridor = route.waypoints[index].clearance;
        let speed = self.max_speed.min(distance.min(self.lookahead));
        let speed = if corridor > 0.0 {
            speed.min(corridor * 0.99)
        } else {
            speed
        };
        Ok(SteeringCommand {
            forward: if distance > self.arrival_radius {
                1.0
            } else {
                0.0
            },
            turn,
            speed,
        })
    }

    /// Computes a `SteeringCommand` toward a Kalman-tracked `MovingTargetState` predicted
    /// `lead_time_s` ahead (`PROP-TRACK-01`), reusing the single corridor speed clamp and
    /// `SteeringCommand` contract with zero separate targeting actuator.
    pub fn update_moving_target(
        &self,
        pose: Pose2D,
        target: MovingTargetState,
        lead_time_s: f64,
        clearance: f64,
    ) -> Result<SteeringCommand, &'static str> {
        if !pose.valid()
            || self.lookahead <= 0.0
            || self.max_speed <= 0.0
            || self.arrival_radius < 0.0
        {
            return Err("invalid steering inputs");
        }
        let intercept = target.predict_waypoint(lead_time_s, clearance)?;
        let here = Waypoint::new(pose.x, pose.y);
        let distance = here.distance_2d(&intercept);
        if distance <= self.arrival_radius {
            return Ok(SteeringCommand {
                forward: 0.0,
                turn: 0.0,
                speed: 0.0,
            });
        }
        let desired = (intercept.y - pose.y).atan2(intercept.x - pose.x);
        let turn = wrap(desired - pose.yaw_rad).clamp(-1.0, 1.0);
        let speed = self.max_speed.min(distance.min(self.lookahead));
        let speed = if clearance > 0.0 {
            speed.min(clearance * 0.99)
        } else {
            speed
        };
        Ok(SteeringCommand {
            forward: 1.0,
            turn,
            speed,
        })
    }
}
