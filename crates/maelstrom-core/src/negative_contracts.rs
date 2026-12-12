#![forbid(unsafe_code)]
//! `negative_contracts`: Production guards enforcing the four language-agnostic AutoWizard
//! negative-contract portability invariants:
//! 1. [`AtomicTaskDeduplicator`] — eliminates check-then-act (TOCTOU) duplicate task queuing.
//! 2. [`BoundedJitterPoller`] — enforces monotonic clock progression and bounded `±10%` poll jitter.
//! 3. [`StrictTemplateValidator`] — fails fast at initialization with exit code `2` on missing vars.
//! 4. [`VisionCircuitBreaker`] — trips stalled/timed-out OCR into `Degraded` fallback without blocking.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.guards.negative-contracts",
        inputs: &["task-ingest", "ticks"],
        outputs: &["ingest-verdict", "poll-delay"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

/// Standardized CLI/config process exit codes (`0` nominal, `1` runtime I/O, `2` config/usage).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValidationExitCode {
    Nominal = 0,
    RuntimeFailure = 1,
    ConfigUsageError = 2,
}

/// Outcome of presenting a job/artifact digest to [`AtomicTaskDeduplicator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IngestVerdict {
    Queued,
    Deduplicated,
}

/// Bounded-capacity atomic deduplicator preventing TOCTOU double-ingestion of identical job hashes.
#[derive(Debug, Clone)]
pub struct AtomicTaskDeduplicator {
    capacity: usize,
    order: VecDeque<String>,
    active: BTreeSet<String>,
}

impl AtomicTaskDeduplicator {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            order: VecDeque::new(),
            active: BTreeSet::new(),
        }
    }

    /// Atomically checks and inserts `token`. Consecutive/duplicate calls return `Deduplicated`.
    pub fn ingest(&mut self, token: &str) -> IngestVerdict {
        if self.active.contains(token) {
            return IngestVerdict::Deduplicated;
        }
        if self.active.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.active.remove(&oldest);
            }
        }
        let owned = token.to_string();
        self.order.push_back(owned.clone());
        self.active.insert(owned);
        IngestVerdict::Queued
    }

    #[must_use]
    pub fn active_queue_len(&self) -> usize {
        self.active.len()
    }
}

/// Deterministic monotonic poller enforcing `T * (1 - alpha) <= dt <= T * (1 + alpha)`
/// and rejecting backwards monotonic timestamps without mutating state.
#[derive(Debug, Clone)]
pub struct BoundedJitterPoller {
    base_interval_ms: f64,
    jitter_ratio: f64,
    prng_state: u64,
    last_monotonic_ms: Option<f64>,
}

impl BoundedJitterPoller {
    /// Creates a poller with `base_interval_ms` and symmetric jitter ratio `jitter_ratio` (clamped to `[0.0, 0.5]`).
    #[must_use]
    pub fn new(base_interval_ms: f64, jitter_ratio: f64, seed: u64) -> Self {
        Self {
            base_interval_ms: base_interval_ms.max(1.0),
            jitter_ratio: jitter_ratio.clamp(0.0, 0.5),
            prng_state: if seed == 0 {
                // Non-zero SplitMix64 default seed.
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
            last_monotonic_ms: None,
        }
    }

    /// hot_path
    ///
    /// Computes the next delay in milliseconds strictly within `[base * (1 - alpha), base * (1 + alpha)]`.
    pub fn next_delay_ms(&mut self) -> f64 {
        // xorshift64* deterministic PRNG (zero-alloc, reproducible in offline replay).
        let mut x = self.prng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.prng_state = x;
        let mixed = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        // Symmetric unit interval [-1.0, +1.0] from top 53 bits.
        let unit_01 = ((mixed >> 11) as f64) * (1.0 / ((1u64 << 53) as f64));
        let signed = (unit_01 * 2.0 - 1.0).clamp(-1.0, 1.0);
        self.base_interval_ms * (1.0 + signed * self.jitter_ratio)
    }

    /// Validates that `now_ms` comes from a non-decreasing monotonic source; rejects backwards skew without mutation.
    pub fn record_monotonic_tick(&mut self, now_ms: f64) -> Result<f64, &'static str> {
        if !now_ms.is_finite() || now_ms < 0.0 {
            return Err("invalid_monotonic_timestamp");
        }
        if let Some(prev) = self.last_monotonic_ms {
            if now_ms < prev {
                return Err("monotonic_clock_regressed");
            }
            self.last_monotonic_ms = Some(now_ms);
            Ok(now_ms - prev)
        } else {
            self.last_monotonic_ms = Some(now_ms);
            Ok(0.0)
        }
    }
}

/// Structured error returned when a required template/config variable is missing at startup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateValidationError {
    pub exit_code: ValidationExitCode,
    pub kind: &'static str,
    pub variable_name: String,
}

/// Eagerly validates all `{{VAR}}` placeholders before rendering so missing keys fail fast with exit code `2`.
pub struct StrictTemplateValidator;

impl StrictTemplateValidator {
    pub fn render_safe(
        template: &str,
        vars: &BTreeMap<String, String>,
    ) -> Result<String, TemplateValidationError> {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(open) = rest.find("{{") {
            out.push_str(&rest[..open]);
            let after_open = &rest[open + 2..];
            let Some(close) = after_open.find("}}") else {
                return Err(TemplateValidationError {
                    exit_code: ValidationExitCode::ConfigUsageError,
                    kind: "unclosed_template_placeholder",
                    variable_name: String::new(),
                });
            };
            let key = after_open[..close].trim();
            if key.is_empty() {
                return Err(TemplateValidationError {
                    exit_code: ValidationExitCode::ConfigUsageError,
                    kind: "empty_template_placeholder",
                    variable_name: String::new(),
                });
            }
            let Some(val) = vars.get(key) else {
                return Err(TemplateValidationError {
                    exit_code: ValidationExitCode::ConfigUsageError,
                    kind: "missing_required_var",
                    variable_name: key.to_string(),
                });
            };
            out.push_str(val);
            rest = &after_open[close + 2..];
        }
        out.push_str(rest);
        Ok(out)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisionSubsystemState {
    Nominal,
    Degraded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisionAcquireOutcome {
    PrimaryOcr,
    TimeoutTripped,
    ClassifierFailed,
    DegradedFallback,
}

/// Deadline-enforcing vision/OCR circuit breaker preventing stalled OCR engines from hanging actuation.
#[derive(Debug, Clone)]
pub struct VisionCircuitBreaker {
    timeout_ms: f64,
    failure_threshold: u32,
    recovery_successes_required: u32,
    state: VisionSubsystemState,
    consecutive_failures: u32,
    consecutive_recovery_probes: u32,
}

impl VisionCircuitBreaker {
    #[must_use]
    pub fn new(timeout_ms: f64, failure_threshold: u32, recovery_successes_required: u32) -> Self {
        Self {
            timeout_ms: timeout_ms.max(1.0),
            failure_threshold: failure_threshold.max(1),
            recovery_successes_required: recovery_successes_required.max(1),
            state: VisionSubsystemState::Nominal,
            consecutive_failures: 0,
            consecutive_recovery_probes: 0,
        }
    }

    #[must_use]
    pub const fn state(&self) -> VisionSubsystemState {
        self.state
    }

    /// Evaluates one bounded OCR attempt (`elapsed_ms`, `succeeded`) and transitions to `Degraded` on timeout/fault.
    pub fn observe_ocr_attempt(
        &mut self,
        elapsed_ms: f64,
        succeeded: bool,
    ) -> VisionAcquireOutcome {
        let timed_out = !elapsed_ms.is_finite() || elapsed_ms >= self.timeout_ms;
        if timed_out || !succeeded {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            self.consecutive_recovery_probes = 0;
            if timed_out || self.consecutive_failures >= self.failure_threshold {
                self.state = VisionSubsystemState::Degraded;
            }
            return if timed_out {
                VisionAcquireOutcome::TimeoutTripped
            } else {
                VisionAcquireOutcome::ClassifierFailed
            };
        }

        self.consecutive_failures = 0;
        if self.state == VisionSubsystemState::Degraded {
            self.consecutive_recovery_probes = self.consecutive_recovery_probes.saturating_add(1);
            if self.consecutive_recovery_probes >= self.recovery_successes_required {
                self.state = VisionSubsystemState::Nominal;
                self.consecutive_recovery_probes = 0;
            }
        }
        VisionAcquireOutcome::PrimaryOcr
    }

    /// Acquires a non-blocking geometric/hash fallback reading while the OCR circuit breaker is `Degraded`.
    #[must_use]
    pub const fn acquire_frame_fallback(&self) -> VisionAcquireOutcome {
        match self.state {
            VisionSubsystemState::Degraded => VisionAcquireOutcome::DegradedFallback,
            VisionSubsystemState::Nominal => VisionAcquireOutcome::PrimaryOcr,
        }
    }
}
