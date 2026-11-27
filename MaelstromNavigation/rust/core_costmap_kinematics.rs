//! `costmap_kinematics`: Non-holonomic trajectory rollout, space-time dynamic mob avoidance,
//! and Dynamic Window Approach (DWA) kinematic motion planning over `Nav2Costmap`.
//!
//! Evaluates candidate `(v, ω)` velocity pairs forward through non-holonomic circular arcs,
//! scoring them against static obstacles, footprint inflation, dynamic moving mobs, goal distance,
//! and heading alignment, outputting actionable `SteeringCommand` driving pulses.

use alloc::vec::Vec;
use core::f64::consts::PI;
use serde::{Deserialize, Serialize};

use crate::costmap::{
    Nav2Costmap, Vec2D, COST_FREE, COST_INSCRIBED_INFLATED, COST_LETHAL_OBSTACLE,
};
use crate::steering::{Pose2D, SteeringCommand};

/// Physical and kinematic limits for character movement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KinematicLimits {
    /// Maximum forward linear velocity in units/second (base run speed, e.g. 25.0).
    pub max_linear_velocity: f64,
    /// Maximum angular turn velocity in radians/second (e.g. ~3.0 rad/s ≈ 172°/s).
    pub max_angular_velocity: f64,
    /// Maximum linear forward acceleration in units/second^2.
    pub linear_acceleration: f64,
    /// Maximum linear braking deceleration in units/second^2.
    pub linear_deceleration: f64,
    /// Maximum angular acceleration in radians/second^2.
    pub angular_acceleration: f64,
    /// Active mount speed multiplier (e.g. 1.0 = on foot, 1.4 = +40% mount).
    pub mount_multiplier: f64,
}

impl Default for KinematicLimits {
    fn default() -> Self {
        Self {
            max_linear_velocity: 25.0,
            max_angular_velocity: 3.0,
            linear_acceleration: 50.0,
            linear_deceleration: 60.0,
            angular_acceleration: 10.0,
            mount_multiplier: 1.0,
        }
    }
}

impl KinematicLimits {
    pub fn new(max_v: f64, max_w: f64, accel: f64, decel: f64) -> Self {
        Self {
            max_linear_velocity: max_v.max(1.0),
            max_angular_velocity: max_w.max(0.1),
            linear_acceleration: accel.max(1.0),
            linear_deceleration: decel.max(1.0),
            angular_acceleration: 10.0,
            mount_multiplier: 1.0,
        }
    }

    pub fn with_mount(mut self, multiplier: f64) -> Self {
        self.mount_multiplier = multiplier.clamp(0.5, 3.0);
        self
    }

    /// Effective maximum linear velocity including active mount speed.
    pub fn effective_max_v(&self) -> f64 {
        self.max_linear_velocity * self.mount_multiplier
    }

    /// Minimum turning radius at current linear velocity: R = v / ω_max.
    pub fn min_turning_radius(&self, current_v: f64) -> f64 {
        current_v.abs() / self.max_angular_velocity
    }

    /// Theoretical stopping distance under maximum deceleration: d_stop = v^2 / (2 * a_decel).
    pub fn stopping_distance(&self, current_v: f64) -> f64 {
        let v = current_v.abs();
        (v * v) / (2.0 * self.linear_deceleration)
    }

    /// Computes the achievable velocity window [v_min, v_max, w_min, w_max] given current velocity and dt.
    pub fn dynamic_window(&self, cur_v: f64, cur_w: f64, dt: f64) -> (f64, f64, f64, f64) {
        let max_v = self.effective_max_v();
        let v_min = (cur_v - self.linear_deceleration * dt).clamp(0.0, max_v);
        let v_max = (cur_v + self.linear_acceleration * dt).clamp(0.0, max_v);

        let w_min = (cur_w - self.angular_acceleration * dt)
            .clamp(-self.max_angular_velocity, self.max_angular_velocity);
        let w_max = (cur_w + self.angular_acceleration * dt)
            .clamp(-self.max_angular_velocity, self.max_angular_velocity);

        (v_min, v_max, w_min, w_max)
    }
}

/// A single time-parameterized waypoint along a simulated kinematic trajectory.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrajectoryStep {
    pub time_s: f64,
    pub pose: Pose2D,
    pub linear_v: f64,
    pub angular_w: f64,
}

/// A forward-projected non-holonomic kinematic trajectory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KinematicTrajectory {
    pub target_v: f64,
    pub target_w: f64,
    pub steps: Vec<TrajectoryStep>,
    pub total_duration_s: f64,
    pub length: f64,
}

impl KinematicTrajectory {
    pub fn end_pose(&self) -> Option<Pose2D> {
        self.steps.last().map(|s| s.pose)
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

/// Evaluation score and safety metrics for a candidate kinematic trajectory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrajectoryEvaluation {
    pub trajectory: KinematicTrajectory,
    pub is_lethal: bool,
    pub max_cost: u8,
    pub goal_distance_cost: f64,
    pub heading_alignment_cost: f64,
    pub costmap_threat_cost: f64,
    pub smoothness_cost: f64,
    pub velocity_reward: f64,
    /// Composite optimization cost: lower is better. Lethal trajectories have total_cost = f64::INFINITY.
    pub total_cost: f64,
}

/// Configuration parameters for the DWA costmap kinematic planner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CostmapKinematicConfig {
    /// Prediction forward simulation horizon in seconds (e.g. 1.5 - 2.5s).
    pub prediction_horizon_s: f64,
    /// Simulation integration timestep in seconds (e.g. 0.05 - 0.10s).
    pub sim_dt_s: f64,
    /// Number of candidate linear velocity samples across the dynamic window.
    pub v_samples: usize,
    /// Number of candidate angular velocity samples across the dynamic window.
    pub w_samples: usize,
    /// Weight for distance to goal at trajectory endpoint.
    pub weight_goal_distance: f64,
    /// Weight for heading alignment towards goal.
    pub weight_heading: f64,
    /// Weight for costmap static and dynamic mob threat accumulation.
    pub weight_costmap: f64,
    /// Weight penalizing high yaw rates for smooth driving.
    pub weight_smoothness: f64,
    /// Reward weight for higher forward progress velocity.
    pub weight_velocity: f64,
    /// Distance threshold (units) to consider target arrived.
    pub arrival_threshold: f64,
}

impl Default for CostmapKinematicConfig {
    fn default() -> Self {
        Self {
            prediction_horizon_s: 2.0,
            sim_dt_s: 0.10,
            v_samples: 5,
            w_samples: 11,
            weight_goal_distance: 1.5,
            weight_heading: 1.0,
            weight_costmap: 3.0,
            weight_smoothness: 0.25,
            weight_velocity: 0.8,
            arrival_threshold: 8.0,
        }
    }
}

/// Dynamic Window Approach non-holonomic kinematic trajectory planner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostmapKinematicPlanner {
    pub limits: KinematicLimits,
    pub config: CostmapKinematicConfig,
}

impl CostmapKinematicPlanner {
    pub fn new(limits: KinematicLimits, config: CostmapKinematicConfig) -> Self {
        Self { limits, config }
    }

    /// Forward-integrates unicycle kinematics for a constant `(v, ω)` pair across the horizon.
    pub fn generate_trajectory(
        &self,
        start_pose: &Pose2D,
        target_v: f64,
        target_w: f64,
    ) -> KinematicTrajectory {
        let step_count = (self.config.prediction_horizon_s / self.config.sim_dt_s).round() as usize;
        let mut steps = Vec::with_capacity(step_count + 1);

        let mut cur_pose = *start_pose;
        let mut cur_time = 0.0;
        let mut total_length = 0.0;

        steps.push(TrajectoryStep {
            time_s: 0.0,
            pose: cur_pose,
            linear_v: target_v,
            angular_w: target_w,
        });

        let dt = self.config.sim_dt_s;

        for _ in 0..step_count {
            cur_time += dt;

            // Analytical circular arc integration
            if target_w.abs() < 1e-5 {
                // Straight line
                let dist = target_v * dt;
                cur_pose.x += dist * cur_pose.yaw_rad.cos();
                cur_pose.y += dist * cur_pose.yaw_rad.sin();
                total_length += dist.abs();
            } else {
                // Circular arc
                let theta_new = cur_pose.yaw_rad + target_w * dt;
                let r = target_v / target_w;
                let dx = r * (theta_new.sin() - cur_pose.yaw_rad.sin());
                let dy = -r * (theta_new.cos() - cur_pose.yaw_rad.cos());

                cur_pose.x += dx;
                cur_pose.y += dy;
                cur_pose.yaw_rad = normalize_angle(theta_new);
                total_length += (target_v * dt).abs();
            }

            steps.push(TrajectoryStep {
                time_s: cur_time,
                pose: cur_pose,
                linear_v: target_v,
                angular_w: target_w,
            });
        }

        KinematicTrajectory {
            target_v,
            target_w,
            steps,
            total_duration_s: cur_time,
            length: total_length,
        }
    }

    /// Evaluates a trajectory against space-time `Nav2Costmap` and goal location.
    pub fn evaluate_trajectory(
        &self,
        trajectory: KinematicTrajectory,
        costmap: &Nav2Costmap,
        goal: &Vec2D,
    ) -> TrajectoryEvaluation {
        if trajectory.is_empty() {
            return TrajectoryEvaluation {
                trajectory,
                is_lethal: true,
                max_cost: COST_LETHAL_OBSTACLE,
                goal_distance_cost: f64::INFINITY,
                heading_alignment_cost: f64::INFINITY,
                costmap_threat_cost: f64::INFINITY,
                smoothness_cost: 0.0,
                velocity_reward: 0.0,
                total_cost: f64::INFINITY,
            };
        }

        let mut is_lethal = false;
        let mut max_cost = COST_FREE;
        let mut costmap_accum = 0.0;

        // Sample cost along the trajectory at each step's timestamp
        for step in &trajectory.steps {
            let pt = step.pose.to_vec2d();
            let cost = costmap.evaluate_cost(pt, step.time_s);

            if cost > max_cost {
                max_cost = cost;
            }

            if cost >= COST_INSCRIBED_INFLATED {
                is_lethal = true;
                break;
            }

            costmap_accum += cost as f64 * self.config.sim_dt_s;
        }

        // Terminal safety check: stopping distance clearance at trajectory end
        if !is_lethal {
            if let Some(end_pose) = trajectory.end_pose() {
                let stop_dist = self.limits.stopping_distance(trajectory.target_v);
                let forward_check = Vec2D::new(
                    end_pose.x + stop_dist * end_pose.yaw_rad.cos(),
                    end_pose.y + stop_dist * end_pose.yaw_rad.sin(),
                );
                let terminal_cost =
                    costmap.evaluate_cost(forward_check, trajectory.total_duration_s);
                if terminal_cost >= COST_INSCRIBED_INFLATED {
                    is_lethal = true;
                }
            }
        }

        let end_pose = trajectory.end_pose().unwrap_or(Pose2D::new(0.0, 0.0, 0.0));
        let goal_dist = end_pose.distance_to(goal);

        // Heading alignment: angle error relative to direct line to goal
        let angle_to_goal = end_pose.angle_to(goal);
        let heading_err = (angle_to_goal - end_pose.yaw_rad).abs();
        let heading_alignment = if heading_err > PI {
            2.0 * PI - heading_err
        } else {
            heading_err
        };

        let smoothness = trajectory.target_w.abs();
        let vel_reward = trajectory.target_v / self.limits.effective_max_v().max(1.0);

        let total_cost = if is_lethal {
            f64::INFINITY
        } else {
            (self.config.weight_goal_distance * goal_dist)
                + (self.config.weight_heading * heading_alignment)
                + (self.config.weight_costmap * costmap_accum)
                + (self.config.weight_smoothness * smoothness)
                - (self.config.weight_velocity * vel_reward)
        };

        TrajectoryEvaluation {
            trajectory,
            is_lethal,
            max_cost,
            goal_distance_cost: goal_dist,
            heading_alignment_cost: heading_alignment,
            costmap_threat_cost: costmap_accum,
            smoothness_cost: smoothness,
            velocity_reward: vel_reward,
            total_cost,
        }
    }

    /// Evaluates candidate dynamic window trajectories and returns the optimal evaluation and steering command.
    pub fn plan_best(
        &self,
        current_pose: &Pose2D,
        current_v: f64,
        current_w: f64,
        costmap: &Nav2Costmap,
        goal: &Vec2D,
    ) -> (TrajectoryEvaluation, SteeringCommand) {
        let dist_to_goal = current_pose.distance_to(goal);
        if dist_to_goal <= self.config.arrival_threshold {
            let idle_traj = self.generate_trajectory(current_pose, 0.0, 0.0);
            let eval = self.evaluate_trajectory(idle_traj, costmap, goal);
            return (eval, SteeringCommand::arrived());
        }

        let control_window = (self.config.sim_dt_s * 5.0).max(0.5);
        let (v_min, v_max, w_min, w_max) =
            self.limits
                .dynamic_window(current_v, current_w, control_window);

        let v_samples = self.config.v_samples.max(2);
        let w_samples = self.config.w_samples.max(3);

        let mut best_eval: Option<TrajectoryEvaluation> = None;

        // Sample (v, ω) pairs across the dynamic window
        for i in 0..v_samples {
            let v_frac = (i as f64) / ((v_samples - 1) as f64);
            let v = v_min + v_frac * (v_max - v_min);

            for j in 0..w_samples {
                let w_frac = (j as f64) / ((w_samples - 1) as f64);
                let w = w_min + w_frac * (w_max - w_min);

                let traj = self.generate_trajectory(current_pose, v, w);
                let eval = self.evaluate_trajectory(traj, costmap, goal);

                if !eval.is_lethal {
                    match &best_eval {
                        None => best_eval = Some(eval),
                        Some(current_best) => {
                            if eval.total_cost < current_best.total_cost {
                                best_eval = Some(eval);
                            }
                        }
                    }
                }
            }
        }

        // If no safe forward trajectory exists, engage emergency evasion / stop
        let selected_eval = best_eval.unwrap_or_else(|| {
            // Fallback: evaluate zero forward velocity with rotation away from repulsive gradient
            let rep = costmap.sample_repulsive_gradient(current_pose.to_vec2d(), 0.0, 1.0);
            let evasive_w = if rep.length() > 0.01 {
                let rep_angle = rep.y.atan2(rep.x);
                let diff = normalize_angle(rep_angle - current_pose.yaw_rad);
                if diff > 0.0 {
                    self.limits.max_angular_velocity
                } else {
                    -self.limits.max_angular_velocity
                }
            } else {
                0.0
            };

            let fallback_traj = self.generate_trajectory(current_pose, 0.0, evasive_w);
            self.evaluate_trajectory(fallback_traj, costmap, goal)
        });

        let steering =
            self.trajectory_to_steering_command(&selected_eval.trajectory, current_pose, goal);
        (selected_eval, steering)
    }

    /// Converts an optimal trajectory into an actionable `SteeringCommand`.
    pub fn trajectory_to_steering_command(
        &self,
        trajectory: &KinematicTrajectory,
        current_pose: &Pose2D,
        goal: &Vec2D,
    ) -> SteeringCommand {
        let v = trajectory.target_v;
        let w = trajectory.target_w;
        let dist = current_pose.distance_to(goal);

        if dist <= self.config.arrival_threshold {
            return SteeringCommand::arrived();
        }

        let forward_pulse_ms = if v > 0.5 {
            let duration = (self.config.sim_dt_s * 1000.0).round() as u32;
            duration.clamp(100, 300)
        } else {
            0
        };

        let reverse_pulse_ms = if v < -0.5 {
            let duration = (self.config.sim_dt_s * 1000.0).round() as u32;
            duration.clamp(100, 300)
        } else {
            0
        };

        // Turn pulse calculated from angular velocity relative to max turn rate
        let (turn_left_pulse_ms, turn_right_pulse_ms) = if w > 0.08 {
            let turn_fraction = (w / self.limits.max_angular_velocity).clamp(0.1, 1.0);
            let pulse = ((self.config.sim_dt_s * 1000.0) * turn_fraction).round() as u32;
            (pulse.clamp(50, 250), 0)
        } else if w < -0.08 {
            let turn_fraction = (w.abs() / self.limits.max_angular_velocity).clamp(0.1, 1.0);
            let pulse = ((self.config.sim_dt_s * 1000.0) * turn_fraction).round() as u32;
            (0, pulse.clamp(50, 250))
        } else {
            (0, 0)
        };

        let curvature = if v.abs() > 0.01 { w / v } else { 0.0 };
        let angle_error_rad = current_pose.relative_angle_to(goal);

        SteeringCommand {
            forward_pulse_ms,
            turn_left_pulse_ms,
            turn_right_pulse_ms,
            reverse_pulse_ms,
            curvature,
            angle_error_rad,
            is_arrived: false,
        }
    }
}

/// Normalizes an angle into `[-π, π]`.
#[inline]
pub fn normalize_angle(mut angle: f64) -> f64 {
    while angle > PI {
        angle -= 2.0 * PI;
    }
    while angle < -PI {
        angle += 2.0 * PI;
    }
    angle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::costmap::{
        CostmapComposition, DynamicMobActor, FootprintInflation, ObstacleSegment,
    };

    #[test]
    fn test_kinematic_limits_and_stopping_distance() {
        let limits = KinematicLimits::default();
        assert_eq!(limits.effective_max_v(), 25.0);

        let mounted = limits.with_mount(1.4);
        assert!((mounted.effective_max_v() - 35.0).abs() < 1e-5);

        // d_stop = v^2 / (2 * decel) = 25^2 / (2 * 60) = 625 / 120 = 5.208 m
        let d_stop = limits.stopping_distance(25.0);
        assert!((d_stop - 5.2083).abs() < 1e-3);

        // Dynamic window with dt = 0.1s:
        // v in [25 - 6, 25] = [19, 25]
        let (v_min, v_max, _, _) = limits.dynamic_window(25.0, 0.0, 0.1);
        assert_eq!(v_min, 19.0);
        assert_eq!(v_max, 25.0);
    }

    #[test]
    fn test_circular_arc_integration() {
        let limits = KinematicLimits::default();
        let config = CostmapKinematicConfig::default();
        let planner = CostmapKinematicPlanner::new(limits, config);

        let start = Pose2D::new(0.0, 0.0, 0.0);

        // 1. Pure forward (w = 0)
        let straight = planner.generate_trajectory(&start, 20.0, 0.0);
        assert!(!straight.is_empty());
        let end = straight.end_pose().unwrap();
        assert!((end.x - 40.0).abs() < 1e-3); // 20 units/s * 2.0s = 40.0 units
        assert!(end.y.abs() < 1e-5);
        assert!(end.yaw_rad.abs() < 1e-5);

        // 2. Pure rotation in place (v = 0, w = 1.0 rad/s)
        let spin = planner.generate_trajectory(&start, 0.0, 1.0);
        let spin_end = spin.end_pose().unwrap();
        assert!(spin_end.x.abs() < 1e-5);
        assert!(spin_end.y.abs() < 1e-5);
        assert!((spin_end.yaw_rad - 2.0).abs() < 1e-3); // 1.0 rad/s * 2.0s = 2.0 rad

        // 3. Curved arc (v = 10.0, w = 0.5)
        let curve = planner.generate_trajectory(&start, 10.0, 0.5);
        let curve_end = curve.end_pose().unwrap();
        assert!(curve_end.x > 0.0);
        assert!(curve_end.y > 0.0); // curving left into positive Y
        assert!((curve_end.yaw_rad - 1.0).abs() < 1e-3);
    }

    #[test]
    fn test_space_time_dynamic_mob_collision_avoidance() {
        let limits = KinematicLimits::default();
        let config = CostmapKinematicConfig::default();
        let planner = CostmapKinematicPlanner::new(limits, config);

        let footprint = FootprintInflation::new(5.0, 15.0);
        let mut costmap = Nav2Costmap::new(footprint, CostmapComposition::Max);

        // Place a mob at (30, 0) moving towards the player (-X direction) at 10 units/s
        let mob = DynamicMobActor::new(
            1,
            Vec2D::new(30.0, 0.0),
            Vec2D::new(-10.0, 0.0),
            12.0, // aggro radius 12 units
            20.0, // repulsion radius 20 units
            100.0,
        );
        costmap.add_mob(mob);

        let start_pose = Pose2D::new(0.0, 0.0, 0.0);
        let goal = Vec2D::new(60.0, 0.0);

        // Straight forward trajectory should hit the incoming mob
        let straight_traj = planner.generate_trajectory(&start_pose, 20.0, 0.0);
        let straight_eval = planner.evaluate_trajectory(straight_traj, &costmap, &goal);
        assert!(
            straight_eval.is_lethal,
            "Straight trajectory directly into incoming mob must be lethal"
        );

        // Planner must choose an evasive curving trajectory
        let (best_eval, steering) = planner.plan_best(&start_pose, 10.0, 0.0, &costmap, &goal);
        assert!(
            !best_eval.is_lethal,
            "Planner must find a safe non-lethal evasive trajectory"
        );
        assert!(
            best_eval.trajectory.target_w.abs() > 0.1,
            "Winning trajectory must steer around the mob"
        );
        assert!(
            steering.turn_left_pulse_ms > 0 || steering.turn_right_pulse_ms > 0,
            "Steering command must pulse left or right to avoid mob"
        );
    }

    #[test]
    fn test_static_obstacle_lethal_rejection() {
        let limits = KinematicLimits::default();
        let config = CostmapKinematicConfig::default();
        let planner = CostmapKinematicPlanner::new(limits, config);

        let footprint = FootprintInflation::new(5.0, 15.0);
        let mut costmap = Nav2Costmap::new(footprint, CostmapComposition::Max);

        // Wall blocking x = 20 from y = -20 to y = 20
        costmap.add_obstacle(ObstacleSegment::new(
            Vec2D::new(20.0, -20.0),
            Vec2D::new(20.0, 20.0),
        ));

        let start = Pose2D::new(0.0, 0.0, 0.0);
        let goal = Vec2D::new(50.0, 0.0);

        let traj = planner.generate_trajectory(&start, 20.0, 0.0);
        let eval = planner.evaluate_trajectory(traj, &costmap, &goal);
        assert!(eval.is_lethal);
        assert_eq!(eval.total_cost, f64::INFINITY);
    }

    #[test]
    fn test_goal_seeking_and_arrival() {
        let limits = KinematicLimits::default();
        let config = CostmapKinematicConfig::default();
        let planner = CostmapKinematicPlanner::new(limits, config);

        let footprint = FootprintInflation::new(5.0, 15.0);
        let costmap = Nav2Costmap::new(footprint, CostmapComposition::Max);

        // Character at (0, 0) facing +X, goal at (50, 0)
        let start = Pose2D::new(0.0, 0.0, 0.0);
        let goal = Vec2D::new(50.0, 0.0);

        let (best_eval, cmd) = planner.plan_best(&start, 15.0, 0.0, &costmap, &goal);
        assert!(!best_eval.is_lethal);
        assert!(best_eval.trajectory.target_v > 10.0);
        assert!(cmd.forward_pulse_ms > 0);
        assert_eq!(cmd.is_arrived, false);

        // When already at the goal within arrival threshold
        let near_goal = Pose2D::new(48.0, 0.0, 0.0);
        let (_, arrived_cmd) = planner.plan_best(&near_goal, 0.0, 0.0, &costmap, &goal);
        assert!(arrived_cmd.is_arrived);
        assert_eq!(arrived_cmd.forward_pulse_ms, 0);
    }
}
