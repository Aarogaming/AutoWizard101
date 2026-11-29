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
}
