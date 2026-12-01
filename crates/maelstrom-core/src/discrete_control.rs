//! `discrete_control`: Simulink-compliant discrete PID controller wrapper (`discrete_pid`).

use discrete_pid::{pid, time};

/// Bounded discrete-time PID controller with anti-windup and configurable sample period.
pub struct DiscretePidWrapper {
    inner: pid::PidController<time::Millis, f64>,
}

impl DiscretePidWrapper {
    /// Builds a discrete PID controller with `kp`, `ki`, `kd`, sample period `sample_ms`,
    /// and symmetric output clamp `[-output_limit, +output_limit]`.
    pub fn new(
        kp: f64,
        ki: f64,
        kd: f64,
        sample_ms: u64,
        output_limit: f64,
    ) -> Result<Self, String> {
        let limit = output_limit.abs();
        let config = pid::PidConfigBuilder::default()
            .kp(kp)
            .ki(ki)
            .kd(kd)
            .sample_time(core::time::Duration::from_millis(sample_ms))
            .output_limits(-limit, limit)
            .build()
            .map_err(|e| format!("invalid discrete PID config: {e:?}"))?;
        Ok(Self {
            inner: pid::PidController::new_uninit(config),
        })
    }

    /// hot_path
    ///
    /// Evaluates one discrete step at `timestamp_ms`.
    pub fn step(&mut self, feedback: f64, setpoint: f64, timestamp_ms: u64) -> f64 {
        self.inner
            .compute(feedback, setpoint, time::Millis(timestamp_ms), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discrete_pid_tracks_setpoint_and_clamps_output() {
        let mut ctrl = DiscretePidWrapper::new(2.0, 0.5, 0.1, 10, 1.0).expect("pid");
        let u0 = ctrl.step(0.0, 10.0, 0);
        assert!(u0 <= 1.0 && u0 >= -1.0);
        let u1 = ctrl.step(0.0, 10.0, 20);
        assert!(
            (u1 - 1.0).abs() < 1e-6,
            "expected saturated output 1.0, got {u1}"
        );
        let u2 = ctrl.step(10.0, 10.0, 40);
        assert!(u2.abs() <= 1.0);
    }
}
