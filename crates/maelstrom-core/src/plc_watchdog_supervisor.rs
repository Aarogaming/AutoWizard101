#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `plc_watchdog_supervisor`: Unified IEC 61131-3 scan-cycle evaluator, blocked-contact
//! dry-run diagnostics, `WindowedWatchdog` + 3-strike `CircuitBreaker` + `<1 ms` `ACH`
//! fault diagnosis, and bounded card-ID escalation (`PROP-PLC-01`, `PROP-WATCHDOG-01`,
//! `PROP-CALLOUT-01`, `PROP-BELIEF-01`).
//!
//! # Ownership & Safety Invariants
//! - **3-Phase Scan Isolation (`PROP-PLC-01`):** Every rung reads strictly from the frozen
//!   `input_image` tag snapshot (`InputImage -> Logic -> OutputImage`), and committed scan
//!   metadata advances through [`ScanMachine`] double buffers so any safety veto (`paused`,
//!   `hard_stop_or_takeover`, or open `CircuitBreaker`) rolls back scratch state in O(1)
//!   without exposing partial mutations.
//! - **Blocked-Contact Diagnostics (`PROP-PLC-01`):** [`dry_run_rungs_against_tags`] records
//!   every non-conducting [`LadderContact`] (`Xic`, `Xio`, `Compare`) with its observed value
//!   and threshold alongside staged coil deltas so Studio and MCP callers never guess why a
//!   rung stayed de-energized.
//! - **Watchdog + ACH + Bounded Escalation (`PROP-WATCHDOG-01` / `PROP-CALLOUT-01`):**
//!   Suspiciously fast completions (`TooFast`), proper-time timeouts (`TimedOut`), open
//!   circuit breakers, or high EnKF [`BeliefState`] variance (`EscalateVlm`) emit a structured
//!   [`EscalationCallout`] carrying `<1 ms` [`diagnose_failure`] [`FailureHypothesis`] and an
//!   explicit whitelist of `valid_next_card_ids`. [`resolve_escalation_response`] rejects raw
//!   coordinates, keycodes, unknown card IDs, and timeouts by failing closed to
//!   `safe_fallback_card_id`.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.plc.watchdog-supervise",
        inputs: &["card-scan", "tag-state"],
        outputs: &["escalation", "blocked-contacts"],
        subscribes: &[
            crate::data_service::DataTopic::Context,
            crate::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::ach_diagnosis::{diagnose_failure, AchSensorEvidence, FailureHypothesis};
use crate::belief_state::{BeliefState, UncertaintyAction};
use crate::ladder_logic::{
    scan_cycle_3_phase, CompareOp, LadderContact, LadderRung, RungEvaluationResult,
};
use crate::scan_machine::{ScanMachine, ScanReducer};
use crate::windowed_watchdog::{BreakerState, CircuitBreaker, WatchdogVerdict, WindowedWatchdog};

/// Default consecutive watchdog failures before [`CircuitBreaker`] opens (`PROP-WATCHDOG-01`).
pub const DEFAULT_BREAKER_FAILURE_THRESHOLD: u32 = 3;

/// Default cooldown window (`5,000 ms`) while [`CircuitBreaker`] holds `Open` before probing `HalfOpen`.
pub const DEFAULT_BREAKER_COOLDOWN_MS: u64 = 5_000;

/// Binary tag continuity threshold matching [`LadderContact::Xic`] / [`LadderContact::Xio`] (`0.5`).
pub const XIC_CLOSED_THRESHOLD: f64 = 0.5;

/// Pinpoints one [`LadderContact`] that blocked electrical continuity on a rung during dry-run or scan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockedContactReport {
    /// Zero-based index of the [`LadderRung`] containing the blocked contact.
    pub rung_index: usize,
    /// Zero-based index of the contact inside `rung.contacts`.
    pub contact_index: usize,
    /// Tag key inspected in the frozen `input_image` snapshot.
    pub tag: String,
    /// Human-readable continuity condition required for this contact to conduct.
    pub expected: String,
    /// Observed scalar value in `input_image` (`0.0` when absent).
    pub actual: f64,
}

/// Complete diagnostic report produced by [`dry_run_rungs_against_tags`] (`PROP-PLC-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlcScanDryRunReport {
    /// Per-rung continuity and coil evaluation results from the 3-phase scan.
    pub rung_results: Vec<RungEvaluationResult>,
    /// Exact contacts that failed to conduct across all evaluated rungs.
    pub blocked_contacts: Vec<BlockedContactReport>,
    /// Net tag updates staged and flushed to the output image (`tag -> new_value`).
    pub committed_coil_deltas: BTreeMap<String, f64>,
    /// Number of rungs whose left-to-right contact chain fully conducted.
    pub energized_rung_count: usize,
}

/// Evaluates `rungs` against an immutable `input_image` tag snapshot (`IEC 61131-3` 3-phase scan)
/// and surfaces every blocked contact alongside committed output coil deltas.
#[must_use]
pub fn dry_run_rungs_against_tags(
    rungs: &[LadderRung],
    input_image: &BTreeMap<String, f64>,
    delta_time_ms: f64,
) -> PlcScanDryRunReport {
    let mut blocked_contacts = Vec::new();
    for rung in rungs {
        for (contact_idx, contact) in rung.contacts.iter().enumerate() {
            if !contact.evaluate(input_image) {
                let (tag, expected, actual) = describe_contact_expectation(contact, input_image);
                blocked_contacts.push(BlockedContactReport {
                    rung_index: rung.rung_index,
                    contact_index: contact_idx,
                    tag,
                    expected,
                    actual,
                });
            }
        }
    }

    let mut output_tags = input_image.clone();
    let rung_results = scan_cycle_3_phase(rungs, input_image, &mut output_tags, delta_time_ms);
    let mut committed_coil_deltas = BTreeMap::new();
    for res in &rung_results {
        for (k, v) in &res.updated_tags {
            committed_coil_deltas.insert(k.clone(), *v);
        }
    }
    let energized_rung_count = rung_results.iter().filter(|r| r.energized).count();

    PlcScanDryRunReport {
        rung_results,
        blocked_contacts,
        committed_coil_deltas,
        energized_rung_count,
    }
}

fn describe_contact_expectation(
    contact: &LadderContact,
    input_image: &BTreeMap<String, f64>,
) -> (String, String, f64) {
    match contact {
        LadderContact::Xic { tag } => {
            let actual = input_image.get(tag).copied().unwrap_or(0.0);
            (
                tag.clone(),
                format!("> {XIC_CLOSED_THRESHOLD:.1} (XIC closed)"),
                actual,
            )
        }
        LadderContact::Xio { tag } => {
            let actual = input_image.get(tag).copied().unwrap_or(0.0);
            (
                tag.clone(),
                format!("<= {XIC_CLOSED_THRESHOLD:.1} (XIO open)"),
                actual,
            )
        }
        LadderContact::Compare { tag, op, threshold } => {
            let actual = input_image.get(tag).copied().unwrap_or(0.0);
            let sym = match op {
                CompareOp::Equal => "==",
                CompareOp::NotEqual => "!=",
                CompareOp::Greater => ">",
                CompareOp::GreaterEqual => ">=",
                CompareOp::Less => "<",
                CompareOp::LessEqual => "<=",
            };
            (tag.clone(), format!("{sym} {threshold}"), actual)
        }
        LadderContact::CompareTags { tag, op, other } => {
            let actual = input_image.get(tag).copied().unwrap_or(0.0);
            let limit = input_image
                .get(other)
                .map_or_else(|| String::from("absent"), |v| v.to_string());
            (
                tag.clone(),
                format!("{} {other} ({limit})", op.symbol()),
                actual,
            )
        }
    }
}

/// Fixed-footprint committed state tracked inside [`ScanMachine`] across card scan cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CardScanState {
    /// Total energized rungs observed in the last committed scan cycle.
    pub last_energized_rungs: usize,
    /// Total coil tag deltas flushed in the last committed scan cycle.
    pub last_coil_delta_count: usize,
    /// Last proper elapsed duration (`ms`, excluding loading pauses) recorded on commit.
    pub last_proper_elapsed_ms: u64,
}

/// Fixed-footprint output latch flushed atomically on [`ScanMachine`] commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CardScanOutput {
    /// True when at least one rung conducted and safety/watchdog gates permitted actuation.
    pub actuation_authorized: bool,
    /// True when the scan cycle requested bounded recovery/VLM escalation instead of blind retry.
    pub escalation_latched: bool,
}

/// Domain abort reason causing [`ScanMachine`] to roll back scratch buffers without committing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanAbortReason {
    /// Explicit supervisor pause latch blocked scan commit.
    SupervisorPaused,
    /// OS LL-hook human takeover or hard-stop Escape latch blocked scan commit.
    HardStopOrTakeover,
    /// 3-strike [`CircuitBreaker`] is currently `Open` within its cooldown window.
    CircuitBreakerOpen,
}

/// Pure input frame fed into [`CardScanReducer`] inside [`ScanMachine::tick`].
#[derive(Debug, Clone, Copy)]
pub struct CardScanFrameInput {
    /// Count of rungs energized in the 3-phase ladder evaluation.
    pub energized_rungs: usize,
    /// Count of coil deltas staged by the 3-phase ladder evaluation.
    pub coil_delta_count: usize,
    /// Proper elapsed card execution duration (`ms`, excluding loading pauses).
    pub proper_elapsed_ms: u64,
    /// Whether supervisor pause is latched.
    pub supervisor_paused: bool,
    /// Whether hard-stop or human takeover is latched.
    pub hard_stop_or_takeover: bool,
    /// Whether the [`CircuitBreaker`] currently permits execution.
    pub breaker_allowed: bool,
    /// Whether watchdog or belief-uncertainty escalation should latch on commit.
    pub escalation_needed: bool,
}

/// Zero-heap [`ScanReducer`] binding PLC rung summary + safety interlocks into [`ScanMachine`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CardScanReducer;

impl ScanReducer for CardScanReducer {
    type State = CardScanState;
    type Input = CardScanFrameInput;
    type Output = CardScanOutput;
    type Error = ScanAbortReason;

    fn reduce(
        _current_state: &Self::State,
        input: &Self::Input,
        next_state: &mut Self::State,
        next_output: &mut Self::Output,
    ) -> Result<(), Self::Error> {
        // Mutate scratch buffers before interlock checks so unit tests verify ScanMachine rollback.
        next_state.last_energized_rungs = input.energized_rungs;
        next_state.last_coil_delta_count = input.coil_delta_count;
        next_state.last_proper_elapsed_ms = input.proper_elapsed_ms;
        next_output.actuation_authorized = input.energized_rungs > 0 && !input.escalation_needed;
        next_output.escalation_latched = input.escalation_needed;

        if input.hard_stop_or_takeover {
            return Err(ScanAbortReason::HardStopOrTakeover);
        }
        if input.supervisor_paused {
            return Err(ScanAbortReason::SupervisorPaused);
        }
        if !input.breaker_allowed {
            return Err(ScanAbortReason::CircuitBreakerOpen);
        }
        Ok(())
    }
}

/// Primary trigger reason for emitting an [`EscalationCallout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EscalationReason {
    /// Card completed faster than `WindowedWatchdog::min_duration_ms` (dropped click / skipped UI).
    WatchdogTooFast,
    /// Card exceeded `WindowedWatchdog::max_duration_ms` in proper time.
    WatchdogTimedOut,
    /// 3-strike [`CircuitBreaker`] tripped `Open` after repeated failures.
    CircuitBreakerTripped,
    /// [`BeliefState`] variance exceeded `escalate_variance_threshold` (`PROP-BELIEF-01`).
    HighBeliefUncertainty,
}

/// Bounded escalation packet emitted on watchdog anomaly, circuit-breaker trip, or high belief
/// uncertainty (`PROP-WATCHDOG-01`, `PROP-CALLOUT-01`, `PROP-BELIEF-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EscalationCallout {
    /// Identifier of the card whose scan/watchdog triggered escalation.
    pub card_id: String,
    /// Trigger classification explaining why escalation fired.
    pub reason: EscalationReason,
    /// Raw [`WindowedWatchdog`] verdict for `proper_elapsed_ms`.
    pub watchdog_verdict: WatchdogVerdict,
    /// `<1 ms` [`diagnose_failure`] competing-hypothesis classification.
    pub ach_hypothesis: FailureHypothesis,
    /// Current EnKF [`BeliefState`] scalar variance.
    pub belief_variance: f64,
    /// Current [`BeliefState::uncertainty_action`] recommendation.
    pub uncertainty_action: UncertaintyAction,
    /// Current [`CircuitBreaker`] state after recording this cycle.
    pub breaker_state: BreakerState,
    /// Whitelist of admissible recovery/next card IDs that an external advisor/VLM may choose from.
    pub valid_next_card_ids: Vec<String>,
    /// Deterministic local safe recovery card selected if the advisor times out or proposes invalid data.
    pub safe_fallback_card_id: String,
}

/// Validated card-selection outcome returned by [`resolve_escalation_response`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscalationResolution {
    /// Selected next card ID guaranteed to be either in `valid_next_card_ids` or `safe_fallback_card_id`.
    pub selected_card_id: String,
    /// True when the candidate response was missing, timed out, or rejected outside `valid_next_card_ids`.
    pub used_safe_fallback: bool,
    /// Diagnostic explanation of why the candidate was accepted or rejected.
    pub reason: String,
}

/// Validates an external advisor/VLM escalation choice strictly against `callout.valid_next_card_ids`,
/// failing closed to `callout.safe_fallback_card_id` on timeout, empty input, raw coordinates/keys,
/// or any unknown card identifier (`PROP-CALLOUT-01`).
#[must_use]
pub fn resolve_escalation_response(
    callout: &EscalationCallout,
    candidate_card_id: Option<&str>,
    timed_out: bool,
) -> EscalationResolution {
    if timed_out {
        return EscalationResolution {
            selected_card_id: callout.safe_fallback_card_id.clone(),
            used_safe_fallback: true,
            reason: "advisor-timeout-fallback".to_string(),
        };
    }
    let Some(raw) = candidate_card_id else {
        return EscalationResolution {
            selected_card_id: callout.safe_fallback_card_id.clone(),
            used_safe_fallback: true,
            reason: "missing-candidate-fallback".to_string(),
        };
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return EscalationResolution {
            selected_card_id: callout.safe_fallback_card_id.clone(),
            used_safe_fallback: true,
            reason: "empty-candidate-fallback".to_string(),
        };
    }
    if callout.valid_next_card_ids.iter().any(|c| c == trimmed) {
        EscalationResolution {
            selected_card_id: trimmed.to_string(),
            used_safe_fallback: false,
            reason: "validated-next-card".to_string(),
        }
    } else {
        EscalationResolution {
            selected_card_id: callout.safe_fallback_card_id.clone(),
            used_safe_fallback: true,
            reason: format!("rejected-unlisted-card:{trimmed}"),
        }
    }
}

/// Complete per-cycle evaluation receipt produced by [`CardScanSupervisor::evaluate_card_scan`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardScanEvaluation {
    /// Card identifier evaluated in this scan cycle.
    pub card_id: String,
    /// Whether [`ScanMachine::tick`] committed (`Ok(committed_cycles)`) or rolled back (`Err(reason)`).
    pub committed_cycle: Result<u64, ScanAbortReason>,
    /// [`CardScanOutput`] committed by this tick; all-false when the tick rolled back.
    pub committed_output: CardScanOutput,
    /// 3-phase ladder dry-run report including blocked contacts and coil deltas.
    pub dry_run: PlcScanDryRunReport,
    /// [`WindowedWatchdog`] completion verdict.
    pub watchdog_verdict: WatchdogVerdict,
    /// Current [`CircuitBreaker`] state after updating pass/fail counters.
    pub breaker_state: BreakerState,
    /// Structured escalation callout when watchdog, circuit breaker, or belief variance tripped.
    pub callout: Option<EscalationCallout>,
}

/// Input parameters for a single [`CardScanSupervisor::evaluate_card_scan`] invocation.
#[derive(Debug, Clone)]
pub struct CardScanRequest<'a> {
    /// Identifier of the card being evaluated.
    pub card_id: &'a str,
    /// Ladder rungs governing card execution preconditions and output coils.
    pub rungs: &'a [LadderRung],
    /// Frozen input tag snapshot (`InputImage`).
    pub input_tags: &'a BTreeMap<String, f64>,
    /// Scan delta time (`ms`) for `TON` timers.
    pub delta_time_ms: f64,
    /// Proper elapsed card duration (`ms`, excluding loading pauses) checked by [`WindowedWatchdog`].
    pub proper_elapsed_ms: u64,
    /// Monotonic wall/tick timestamp (`ms`) for [`CircuitBreaker`] cooldown accounting.
    pub now_ms: u64,
    /// Whether supervisor pause is latched.
    pub supervisor_paused: bool,
    /// Whether OS LL-hook human takeover or Escape hard-stop is latched.
    pub hard_stop_or_takeover: bool,
    /// Sub-millisecond sensor evidence fed into [`diagnose_failure`] if an anomaly occurs.
    pub ach_evidence: AchSensorEvidence,
    /// Admissible recovery/next card IDs offered on escalation.
    pub valid_next_card_ids: Vec<String>,
}

/// Stateful per-host supervisor combining [`ScanMachine`], [`WindowedWatchdog`], 3-strike
/// [`CircuitBreaker`], and EnKF [`BeliefState`] (`PROP-PLC-01` + `PROP-WATCHDOG-01`).
#[derive(Debug, Clone)]
pub struct CardScanSupervisor {
    scan_machine: ScanMachine<CardScanReducer>,
    watchdog: WindowedWatchdog,
    breaker: CircuitBreaker,
    belief: BeliefState,
    safe_fallback_card_id: String,
}

impl Default for CardScanSupervisor {
    fn default() -> Self {
        Self::new(
            WindowedWatchdog::new(50, 5_000),
            CircuitBreaker::new(
                DEFAULT_BREAKER_FAILURE_THRESHOLD,
                DEFAULT_BREAKER_COOLDOWN_MS,
            ),
            BeliefState::default(),
            "safe.idle_recover",
        )
    }
}

impl CardScanSupervisor {
    /// Creates a new supervisor with explicit watchdog bounds, circuit breaker, belief state, and safe fallback card ID.
    #[must_use]
    pub fn new(
        watchdog: WindowedWatchdog,
        breaker: CircuitBreaker,
        belief: BeliefState,
        safe_fallback_card_id: impl Into<String>,
    ) -> Self {
        Self {
            scan_machine: ScanMachine::new(CardScanState::default(), CardScanOutput::default()),
            watchdog,
            breaker,
            belief,
            safe_fallback_card_id: safe_fallback_card_id.into(),
        }
    }

    /// Updates the [`WindowedWatchdog`] duration bounds (`min_duration_ms`, `max_duration_ms`).
    pub fn set_watchdog_bounds(&mut self, min_duration_ms: u64, max_duration_ms: u64) {
        self.watchdog = WindowedWatchdog::new(min_duration_ms, max_duration_ms);
    }

    /// Updates the deterministic safe fallback card ID used when escalation times out or rejects a candidate.
    pub fn set_safe_fallback_card(&mut self, card_id: impl Into<String>) {
        self.safe_fallback_card_id = card_id.into();
    }

    /// Mutable access to the EnKF [`BeliefState`] so dead-reckoning and sensor assimilation hooks update variance.
    pub fn belief_mut(&mut self) -> &mut BeliefState {
        &mut self.belief
    }

    /// Immutable snapshot of the EnKF [`BeliefState`].
    #[must_use]
    pub const fn belief(&self) -> &BeliefState {
        &self.belief
    }

    /// Current [`CircuitBreaker`] state (`Closed`, `Open`, `HalfOpen`).
    #[must_use]
    pub fn breaker_state(&self) -> BreakerState {
        self.breaker.state()
    }

    /// Count of committed scan cycles on the underlying [`ScanMachine`].
    #[must_use]
    pub const fn committed_cycles(&self) -> u64 {
        self.scan_machine.committed_cycles()
    }

    /// Executes one full guarded scan & watchdog evaluation cycle:
    /// 1. Runs 3-phase [`dry_run_rungs_against_tags`] over the frozen `input_tags`.
    /// 2. Checks [`CircuitBreaker::allow_call`], [`WindowedWatchdog::evaluate_completion`], and [`BeliefState::uncertainty_action`].
    /// 3. Commits or rolls back [`ScanMachine`] atomically.
    /// 4. Emits a `<1 ms` ACH [`EscalationCallout`] on watchdog anomaly, breaker open, or high belief uncertainty.
    pub fn evaluate_card_scan(&mut self, req: CardScanRequest<'_>) -> CardScanEvaluation {
        let dry_run = dry_run_rungs_against_tags(req.rungs, req.input_tags, req.delta_time_ms);
        let breaker_allowed = self.breaker.allow_call(req.now_ms);
        let watchdog_verdict = self.watchdog.evaluate_completion(req.proper_elapsed_ms);
        let uncertainty_action = self.belief.uncertainty_action();

        let watchdog_failed = !matches!(watchdog_verdict, WatchdogVerdict::Ok);
        let high_uncertainty = matches!(uncertainty_action, UncertaintyAction::EscalateVlm);
        let escalation_needed = !breaker_allowed || watchdog_failed || high_uncertainty;

        let frame_input = CardScanFrameInput {
            energized_rungs: dry_run.energized_rung_count,
            coil_delta_count: dry_run.committed_coil_deltas.len(),
            proper_elapsed_ms: req.proper_elapsed_ms,
            supervisor_paused: req.supervisor_paused,
            hard_stop_or_takeover: req.hard_stop_or_takeover,
            breaker_allowed,
            escalation_needed,
        };

        let committed_cycle = self.scan_machine.tick(&frame_input);

        if committed_cycle.is_ok() {
            if watchdog_failed {
                self.breaker.record_failure(req.now_ms);
            } else {
                self.breaker.record_success();
            }
        }

        let breaker_state = self.breaker.state();
        let callout = if !breaker_allowed
            || breaker_state == BreakerState::Open
            || watchdog_failed
            || high_uncertainty
        {
            let reason = if !breaker_allowed || breaker_state == BreakerState::Open {
                EscalationReason::CircuitBreakerTripped
            } else {
                match watchdog_verdict {
                    WatchdogVerdict::TooFast { .. } => EscalationReason::WatchdogTooFast,
                    WatchdogVerdict::TimedOut { .. } => EscalationReason::WatchdogTimedOut,
                    WatchdogVerdict::Ok => EscalationReason::HighBeliefUncertainty,
                }
            };
            let ach_hypothesis = diagnose_failure(&req.ach_evidence);
            Some(EscalationCallout {
                card_id: req.card_id.to_string(),
                reason,
                watchdog_verdict,
                ach_hypothesis,
                belief_variance: self.belief.variance,
                uncertainty_action,
                breaker_state,
                valid_next_card_ids: req.valid_next_card_ids,
                safe_fallback_card_id: self.safe_fallback_card_id.clone(),
            })
        } else {
            None
        };

        CardScanEvaluation {
            card_id: req.card_id.to_string(),
            committed_cycle,
            // The machine keeps the last committed latch across a rollback. Reporting it here would
            // show a vetoed scan (hard stop, pause, open breaker) as still authorized.
            committed_output: match committed_cycle {
                Ok(_) => *self.scan_machine.output(),
                Err(_) => CardScanOutput::default(),
            },
            dry_run,
            watchdog_verdict,
            breaker_state,
            callout,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ladder_logic::LadderCoil;

    #[test]
    fn dry_run_surfaces_exact_blocked_contact_and_three_phase_coil_delta() {
        let rung = LadderRung::new(0, "Cast Meteor Gate")
            .with_contact(LadderContact::Xic {
                tag: "target.foreground".into(),
            })
            .with_contact(LadderContact::Compare {
                tag: "COMBAT.PIPS".into(),
                op: CompareOp::GreaterEqual,
                threshold: 4.0,
            })
            .with_coil(LadderCoil::Ote {
                tag: "CMD.CAST".into(),
            });

        let mut tags = BTreeMap::new();
        tags.insert("target.foreground".into(), 1.0);
        tags.insert("COMBAT.PIPS".into(), 2.0);

        let blocked_report = dry_run_rungs_against_tags(core::slice::from_ref(&rung), &tags, 50.0);
        assert_eq!(blocked_report.energized_rung_count, 0);
        assert_eq!(blocked_report.blocked_contacts.len(), 1);
        assert_eq!(blocked_report.blocked_contacts[0].rung_index, 0);
        assert_eq!(blocked_report.blocked_contacts[0].contact_index, 1);
        assert_eq!(blocked_report.blocked_contacts[0].tag, "COMBAT.PIPS");
        assert_eq!(blocked_report.blocked_contacts[0].actual, 2.0);
        assert_eq!(
            blocked_report.committed_coil_deltas.get("CMD.CAST"),
            Some(&0.0)
        );

        tags.insert("COMBAT.PIPS".into(), 4.0);
        let ok_report = dry_run_rungs_against_tags(&[rung], &tags, 50.0);
        assert_eq!(ok_report.energized_rung_count, 1);
        assert!(ok_report.blocked_contacts.is_empty());
        assert_eq!(ok_report.committed_coil_deltas.get("CMD.CAST"), Some(&1.0));
    }

    #[test]
    fn scan_supervisor_rolls_back_on_interlock_veto_and_trips_watchdog_ach_callout() {
        let rung = LadderRung::new(0, "Move Forward")
            .with_contact(LadderContact::Xic {
                tag: "target.foreground".into(),
            })
            .with_coil(LadderCoil::Ote {
                tag: "CMD.MOVE".into(),
            });
        let mut tags = BTreeMap::new();
        tags.insert("target.foreground".into(), 1.0);

        let mut sup = CardScanSupervisor::default();

        // 1. Healthy completion inside [50ms, 5000ms] commits cycle 1 with no callout.
        let ok_eval = sup.evaluate_card_scan(CardScanRequest {
            card_id: "nav.walk",
            rungs: core::slice::from_ref(&rung),
            input_tags: &tags,
            delta_time_ms: 50.0,
            proper_elapsed_ms: 350,
            now_ms: 1_000,
            supervisor_paused: false,
            hard_stop_or_takeover: false,
            ach_evidence: AchSensorEvidence {
                window_focused: true,
                target_still_visible: true,
                ..Default::default()
            },
            valid_next_card_ids: vec!["nav.strafe_unstick".into(), "safe.idle_recover".into()],
        });
        assert_eq!(ok_eval.committed_cycle, Ok(1));
        assert!(ok_eval.committed_output.actuation_authorized);
        assert!(ok_eval.callout.is_none());

        // 2. Hard-stop veto rolls back scratch buffers; committed_cycles stays 1.
        let veto_eval = sup.evaluate_card_scan(CardScanRequest {
            card_id: "nav.walk",
            rungs: core::slice::from_ref(&rung),
            input_tags: &tags,
            delta_time_ms: 50.0,
            proper_elapsed_ms: 400,
            now_ms: 1_100,
            supervisor_paused: false,
            hard_stop_or_takeover: true,
            ach_evidence: AchSensorEvidence::default(),
            valid_next_card_ids: vec![],
        });
        assert_eq!(
            veto_eval.committed_cycle,
            Err(ScanAbortReason::HardStopOrTakeover)
        );
        assert_eq!(sup.committed_cycles(), 1);
        // The authorization committed by cycle 1 must not be reported for the vetoed cycle.
        assert_eq!(veto_eval.committed_output, CardScanOutput::default());

        // 3. Three consecutive timeouts diagnose GeometrySnag and trip 3-strike CircuitBreaker Open.
        for step in 0..3u64 {
            let timed_out_eval = sup.evaluate_card_scan(CardScanRequest {
                card_id: "nav.walk",
                rungs: core::slice::from_ref(&rung),
                input_tags: &tags,
                delta_time_ms: 50.0,
                proper_elapsed_ms: 6_200,
                now_ms: 2_000 + step * 100,
                supervisor_paused: false,
                hard_stop_or_takeover: false,
                ach_evidence: AchSensorEvidence {
                    window_focused: true,
                    flow_stagnant: true,
                    ..Default::default()
                },
                valid_next_card_ids: vec!["nav.strafe_unstick".into()],
            });
            let callout = timed_out_eval.callout.expect("callout on timeout");
            assert_eq!(callout.ach_hypothesis, FailureHypothesis::GeometrySnag);
            if step < 2 {
                assert_eq!(callout.reason, EscalationReason::WatchdogTimedOut);
                assert_eq!(timed_out_eval.breaker_state, BreakerState::Closed);
            } else {
                assert_eq!(callout.reason, EscalationReason::CircuitBreakerTripped);
                assert_eq!(timed_out_eval.breaker_state, BreakerState::Open);
            }
        }
    }

    #[test]
    fn escalation_response_accepts_only_valid_card_ids_and_falls_back_deterministically() {
        let mut sup = CardScanSupervisor::default();
        sup.belief_mut().predict_step(0.0, 2.0); // Exceeds escalate_variance_threshold (1.5)
        let eval = sup.evaluate_card_scan(CardScanRequest {
            card_id: "combat.cast",
            rungs: &[],
            input_tags: &BTreeMap::new(),
            delta_time_ms: 16.0,
            proper_elapsed_ms: 250,
            now_ms: 500,
            supervisor_paused: false,
            hard_stop_or_takeover: false,
            ach_evidence: AchSensorEvidence {
                window_focused: false,
                state_hash_surprise: true,
                ..Default::default()
            },
            valid_next_card_ids: vec!["ui.dismiss_modal".into(), "combat.pass".into()],
        });
        let callout = eval.callout.expect("high belief variance callout");
        assert_eq!(callout.reason, EscalationReason::HighBeliefUncertainty);
        assert_eq!(
            callout.ach_hypothesis,
            FailureHypothesis::ModalPopupOrFocusTheft
        );

        let accepted = resolve_escalation_response(&callout, Some("ui.dismiss_modal"), false);
        assert!(!accepted.used_safe_fallback);
        assert_eq!(accepted.selected_card_id, "ui.dismiss_modal");

        // Reject raw coordinates/keys and unlisted card IDs -> deterministic safe fallback.
        let rejected = resolve_escalation_response(&callout, Some("click(960,540)"), false);
        assert!(rejected.used_safe_fallback);
        assert_eq!(rejected.selected_card_id, "safe.idle_recover");

        let timed_out = resolve_escalation_response(&callout, Some("ui.dismiss_modal"), true);
        assert!(timed_out.used_safe_fallback);
        assert_eq!(timed_out.selected_card_id, "safe.idle_recover");
    }
}
