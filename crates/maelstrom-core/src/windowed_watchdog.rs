#![forbid(unsafe_code)]
//! `windowed_watchdog`: Hardware-style Windowed Watchdogs (`min_ms` + `max_ms`)
//! and 3-strike DevOps Circuit Breakers (`Closed | Open | HalfOpen`).

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.safety.windowed-watchdog",
        inputs: &["heartbeats"],
        outputs: &["watchdog-verdict", "breaker-state"],
        subscribes: &[crate::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatchdogVerdict {
    Ok,
    /// Card completed suspiciously fast (< `min_duration_ms`): likely dropped click or skipped screen.
    TooFast {
        elapsed_ms: u64,
        min_ms: u64,
    },
    /// Card exceeded `max_duration_ms` (proper time, excluding loading pauses).
    TimedOut {
        elapsed_ms: u64,
        max_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowedWatchdog {
    pub min_duration_ms: u64,
    pub max_duration_ms: u64,
}

impl WindowedWatchdog {
    pub const fn new(min_duration_ms: u64, max_duration_ms: u64) -> Self {
        Self {
            min_duration_ms,
            max_duration_ms,
        }
    }

    pub fn evaluate_completion(&self, proper_elapsed_ms: u64) -> WatchdogVerdict {
        if proper_elapsed_ms < self.min_duration_ms {
            WatchdogVerdict::TooFast {
                elapsed_ms: proper_elapsed_ms,
                min_ms: self.min_duration_ms,
            }
        } else if proper_elapsed_ms > self.max_duration_ms {
            WatchdogVerdict::TimedOut {
                elapsed_ms: proper_elapsed_ms,
                max_ms: self.max_duration_ms,
            }
        } else {
            WatchdogVerdict::Ok
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BreakerState {
    Closed,
    Open,
    HalfOpen,
}

/// 3-strike Circuit Breaker preventing repeated hammering of broken OCR/VLM/UI paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CircuitBreaker {
    pub failure_threshold: u32,
    pub cooldown_ms: u64,
    state: BreakerState,
    consecutive_failures: u32,
    opened_at_ms: u64,
}

impl CircuitBreaker {
    pub const fn new(failure_threshold: u32, cooldown_ms: u64) -> Self {
        Self {
            failure_threshold,
            cooldown_ms,
            state: BreakerState::Closed,
            consecutive_failures: 0,
            opened_at_ms: 0,
        }
    }

    pub fn state(&self) -> BreakerState {
        self.state
    }

    pub fn allow_call(&mut self, now_ms: u64) -> bool {
        match self.state {
            BreakerState::Closed | BreakerState::HalfOpen => true,
            BreakerState::Open => {
                if now_ms.saturating_sub(self.opened_at_ms) >= self.cooldown_ms {
                    self.state = BreakerState::HalfOpen;
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.state = BreakerState::Closed;
    }

    pub fn record_failure(&mut self, now_ms: u64) {
        self.consecutive_failures += 1;
        if self.state == BreakerState::HalfOpen
            || self.consecutive_failures >= self.failure_threshold
        {
            self.state = BreakerState::Open;
            self.opened_at_ms = now_ms;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windowed_watchdog_catches_too_fast_and_timeout() {
        let wd = WindowedWatchdog::new(50, 2000);
        assert!(matches!(
            wd.evaluate_completion(2),
            WatchdogVerdict::TooFast { .. }
        ));
        assert_eq!(wd.evaluate_completion(250), WatchdogVerdict::Ok);
        assert!(matches!(
            wd.evaluate_completion(2500),
            WatchdogVerdict::TimedOut { .. }
        ));
    }

    #[test]
    fn circuit_breaker_trips_after_threshold_and_recovers_via_half_open() {
        let mut cb = CircuitBreaker::new(3, 1000);
        assert!(cb.allow_call(100));
        cb.record_failure(100);
        cb.record_failure(200);
        assert_eq!(cb.state(), BreakerState::Closed);
        cb.record_failure(300);
        assert_eq!(cb.state(), BreakerState::Open);
        assert!(!cb.allow_call(800));
        assert!(cb.allow_call(1350));
        assert_eq!(cb.state(), BreakerState::HalfOpen);
        cb.record_success();
        assert_eq!(cb.state(), BreakerState::Closed);
    }
}
