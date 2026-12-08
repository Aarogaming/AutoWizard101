//! `dispatch_supervisor`: Deterministic dispatch gate and auto-resume supervisor.
//!
//! Implements the core runtime safety agreement from `AGENTS.md` and `ManualCaptureController`:
//! - NORMAL (fluid) mode: Loading, focus loss, mouse activity, or loss of verification
//!   immediately close the dispatch gate.
//! - The gate auto-resumes ONLY after:
//!   (a) Sustained quiet period (default ≥ 3000 ms),
//!   (b) Visible pre-resume countdown (default ≥ 3000 ms),
//!   (c) Fresh target identity, focus, and cleanup re-verification.
//! - SAFE mode: Explicit per-session caution mode where implicit pauses NEVER auto-resume.
//! - Explicit Pause and Hard Stop: Persistent latches that can never be auto-cleared.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.safety.dispatch-gate",
        inputs: &["pause-triggers", "clock"],
        outputs: &["dispatch-snapshot"],
        subscribes: &[
            crate::data_service::DataTopic::Governance,
            crate::data_service::DataTopic::Actions,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use serde::{Deserialize, Serialize};

/// Operating mode for a dispatch session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperatingMode {
    /// Product default: fluid autonomous operation with sustained-quiet auto-resume.
    Normal,
    /// Explicit per-session caution mode: step-by-step diagnostic dispatch, resume requires explicit trigger.
    Safe,
}

/// State of the dispatch gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DispatchState {
    /// Initial idle state before session start.
    Idle,
    /// Active dispatch permitted (subject to continuous verification).
    Running,
    /// Implicitly paused due to scene loading, window focus loss, or user mouse/keyboard activity
    /// (PackML `Suspending` — external stall).
    ImplicitlyPaused,
    /// PackML `Holding` — internal fault (watchdog trip, snag, missed click) requiring recovery.
    Holding,
    /// Sustained quiet window satisfied; visible pre-resume countdown in progress.
    ResumePending,
    /// User or policy explicit pause latch. Timer/countdown cannot exit this state.
    ExplicitlyPaused,
    /// Session stopping / cleanup in progress.
    Stopping,
    /// Terminal hard-stop state. Cannot be resumed.
    Stopped,
}

/// What caused the most recent implicit pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PauseTrigger {
    None,
    Loading,
    FocusLost,
    MouseActivity,
    VerificationLost,
}

impl PauseTrigger {
    pub const fn reason_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Loading => "loading",
            Self::FocusLost => "focus-lost",
            Self::MouseActivity => "mouse-activity",
            Self::VerificationLost => "verification-lost",
        }
    }
}

/// Immutable snapshot of the dispatch gate state for telemetry, overlays, and receipts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DispatchSnapshot {
    pub mode: OperatingMode,
    pub state: DispatchState,
    pub trigger: PauseTrigger,
    pub may_dispatch: bool,
    pub explicit_latch: bool,
    pub quiet_elapsed_ms: f64,
    pub countdown_remaining_ms: f64,
    pub reason: String,
}

/// Pure dispatch gate supervisor for headless and autonomous execution sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DispatchSupervisor {
    mode: OperatingMode,
    state: DispatchState,
    trigger: PauseTrigger,
    paused_at_ms: f64,
    focus_lost_at_ms: f64,
    countdown_started_at_ms: f64,
    explicit_latch: bool,
    reason: String,
    pub quiet_required_ms: f64,
    pub resume_countdown_ms: f64,
    /// Soft-coded wait-for-focus budget (ms) before failing closed to `ExplicitlyPaused` (default 60,000 ms).
    pub focus_wait_timeout_ms: f64,
}

impl DispatchSupervisor {
    pub const DEFAULT_QUIET_REQUIRED_MS: f64 = 3000.0;
    pub const DEFAULT_RESUME_COUNTDOWN_MS: f64 = 3000.0;
    pub const DEFAULT_FOCUS_WAIT_TIMEOUT_MS: f64 = 60_000.0;

    pub fn new(mode: OperatingMode) -> Self {
        Self {
            mode,
            state: DispatchState::Idle,
            trigger: PauseTrigger::None,
            paused_at_ms: 0.0,
            focus_lost_at_ms: -1.0,
            countdown_started_at_ms: -1.0,
            explicit_latch: false,
            reason: String::from("idle"),
            quiet_required_ms: Self::DEFAULT_QUIET_REQUIRED_MS,
            resume_countdown_ms: Self::DEFAULT_RESUME_COUNTDOWN_MS,
            focus_wait_timeout_ms: Self::DEFAULT_FOCUS_WAIT_TIMEOUT_MS,
        }
    }

    pub fn mode(&self) -> OperatingMode {
        self.mode
    }

    pub fn state(&self) -> DispatchState {
        self.state
    }

    pub fn trigger(&self) -> PauseTrigger {
        self.trigger
    }

    pub fn explicit_latch(&self) -> bool {
        self.explicit_latch
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Primary authorization check. Dispatches are allowed ONLY when running, unlatched,
    /// freshly verified, and not requiring recovery hold.
    pub fn may_dispatch(&self, is_verified: bool, recovery_required: bool) -> bool {
        if self.state != DispatchState::Running || self.explicit_latch {
            return false;
        }
        is_verified && !recovery_required
    }

    pub fn snapshot(
        &self,
        now_ms: f64,
        is_verified: bool,
        recovery_required: bool,
    ) -> DispatchSnapshot {
        let quiet_elapsed = match self.state {
            DispatchState::ImplicitlyPaused | DispatchState::ResumePending => {
                (now_ms - self.paused_at_ms).max(0.0)
            }
            _ => 0.0,
        };

        let countdown_remaining =
            if self.state == DispatchState::ResumePending && self.countdown_started_at_ms >= 0.0 {
                let elapsed = now_ms - self.countdown_started_at_ms;
                (self.resume_countdown_ms - elapsed).max(0.0)
            } else {
                0.0
            };

        DispatchSnapshot {
            mode: self.mode,
            state: self.state,
            trigger: self.trigger,
            may_dispatch: self.may_dispatch(is_verified, recovery_required),
            explicit_latch: self.explicit_latch,
            quiet_elapsed_ms: quiet_elapsed,
            countdown_remaining_ms: countdown_remaining,
            reason: self.reason.clone(),
        }
    }

    /// Starts dispatch from the initial [`DispatchState::Idle`] state.
    ///
    /// Fails closed (no-op) from every non-Idle state so no caller can bypass an implicit pause,
    /// pre-resume countdown, PackML fault hold, explicit latch, or stop state.
    pub fn start(&mut self, _now_ms: f64) {
        if self.explicit_latch || self.state != DispatchState::Idle {
            return;
        }
        self.state = DispatchState::Running;
        self.trigger = PauseTrigger::None;
        self.countdown_started_at_ms = -1.0;
        self.reason = String::from("running");
    }

    /// Triggers an implicit pause from loading, focus loss, or user mouse/keyboard activity.
    ///
    /// Never overwrites `Holding`, `Stopping`, `Stopped`, or an active `explicit_latch`.
    /// Sustained pause triggers while already `ImplicitlyPaused` refresh `paused_at_ms` so the
    /// quiet window only begins after the trigger actually clears.
    pub fn implicit_pause(&mut self, trigger: PauseTrigger, now_ms: f64) {
        if trigger == PauseTrigger::None
            || self.explicit_latch
            || matches!(
                self.state,
                DispatchState::Stopped | DispatchState::Stopping | DispatchState::Holding
            )
        {
            return;
        }
        let safe_now = if now_ms.is_finite() {
            now_ms
        } else {
            f64::INFINITY
        };
        if self.state == DispatchState::ImplicitlyPaused {
            self.trigger = trigger;
            self.paused_at_ms = safe_now;
            if trigger == PauseTrigger::FocusLost && self.focus_lost_at_ms < 0.0 {
                self.focus_lost_at_ms = safe_now;
            }
            self.reason = String::from(trigger.reason_str());
            return;
        }
        // A fresh activity trigger during pre-resume countdown cancels that countdown and restarts quiet window
        self.state = DispatchState::ImplicitlyPaused;
        self.trigger = trigger;
        self.paused_at_ms = safe_now;
        self.focus_lost_at_ms = if trigger == PauseTrigger::FocusLost {
            safe_now
        } else {
            -1.0
        };
        self.countdown_started_at_ms = -1.0;
        self.reason = String::from(trigger.reason_str());
    }

    /// Sets an explicit pause latch. Timer or countdown cannot leave this state.
    pub fn explicit_pause(&mut self, _now_ms: f64) {
        if self.state == DispatchState::Stopped {
            return;
        }
        self.explicit_latch = true;
        self.state = DispatchState::ExplicitlyPaused;
        self.trigger = PauseTrigger::None;
        self.countdown_started_at_ms = -1.0;
        self.reason = String::from("explicit-pause");
    }

    /// Hard stop latch. Permanent termination: cannot be resumed.
    pub fn stop(&mut self, _now_ms: f64) {
        self.explicit_latch = true;
        self.state = DispatchState::Stopped;
        self.countdown_started_at_ms = -1.0;
        self.reason = String::from("stopped");
    }

    /// Resumes dispatch from SAFE mode or after an explicit pause / fault hold.
    ///
    /// Fails closed if stopped, stopping, unverified, recovery hold is required, or in `Normal`
    /// mode while an implicit pause quiet window or pre-resume countdown is still active (`AGENTS.md`
    /// resume rule: Normal-mode implicit pauses must complete sustained quiet + visible countdown).
    pub fn resume(&mut self, _now_ms: f64, is_verified: bool, recovery_required: bool) -> bool {
        if matches!(self.state, DispatchState::Stopped | DispatchState::Stopping) {
            return false;
        }
        if self.mode == OperatingMode::Normal
            && !self.explicit_latch
            && matches!(
                self.state,
                DispatchState::ImplicitlyPaused | DispatchState::ResumePending
            )
        {
            return false;
        }
        if !is_verified || recovery_required {
            return false;
        }
        self.explicit_latch = false;
        self.state = DispatchState::Running;
        self.trigger = PauseTrigger::None;
        self.countdown_started_at_ms = -1.0;
        self.reason = String::from("resumed");
        true
    }

    /// Advances implicit pause timers. In NORMAL mode, transitions to ResumePending
    /// after sustained quiet, and auto-resumes to Running after countdown.
    /// Re-checks verification at every tick and fails closed on non-finite timestamps/windows.
    pub fn observe(&mut self, now_ms: f64, is_verified: bool, recovery_required: bool) {
        if self.mode != OperatingMode::Normal || self.explicit_latch {
            return;
        }
        if !now_ms.is_finite()
            || !self.quiet_required_ms.is_finite()
            || !self.resume_countdown_ms.is_finite()
            || self.quiet_required_ms < 0.0
            || self.resume_countdown_ms < 0.0
        {
            return;
        }

        if self.state == DispatchState::ImplicitlyPaused {
            if !is_verified || recovery_required {
                if self.trigger == PauseTrigger::FocusLost
                    && self.focus_lost_at_ms >= 0.0
                    && self.focus_wait_timeout_ms.is_finite()
                    && self.focus_wait_timeout_ms > 0.0
                    && (now_ms - self.focus_lost_at_ms) >= self.focus_wait_timeout_ms
                {
                    self.explicit_latch = true;
                    self.state = DispatchState::ExplicitlyPaused;
                    self.countdown_started_at_ms = -1.0;
                    self.reason = String::from("focus-wait-timeout");
                    return;
                }
                self.paused_at_ms = now_ms;
                self.reason = String::from(if self.trigger == PauseTrigger::FocusLost {
                    "waiting-for-focus"
                } else {
                    "verification-withheld"
                });
                return;
            }
            if !self.paused_at_ms.is_finite()
                || !((now_ms - self.paused_at_ms) >= self.quiet_required_ms)
            {
                return;
            }
            // Sustained quiet window satisfied -> begin visible countdown
            self.state = DispatchState::ResumePending;
            self.countdown_started_at_ms = now_ms;
            self.reason = String::from("resume-countdown");
            return;
        }

        if self.state == DispatchState::ResumePending {
            if !is_verified || recovery_required {
                // Loss of verification aborts countdown and returns to implicit pause
                self.state = DispatchState::ImplicitlyPaused;
                self.paused_at_ms = now_ms;
                self.countdown_started_at_ms = -1.0;
                self.trigger = PauseTrigger::VerificationLost;
                self.reason = String::from("verification-withheld");
                return;
            }
            if !self.countdown_started_at_ms.is_finite()
                || self.countdown_started_at_ms < 0.0
                || !((now_ms - self.countdown_started_at_ms) >= self.resume_countdown_ms)
            {
                return;
            }
            // Countdown complete -> auto-resume to Running
            self.state = DispatchState::Running;
            self.trigger = PauseTrigger::None;
            self.focus_lost_at_ms = -1.0;
            self.countdown_started_at_ms = -1.0;
            self.reason = String::from("auto-resumed");
        }
    }

    /// Enters PackML `Holding` (internal fault: watchdog trip, snag, missed click).
    /// Distinct from `ImplicitlyPaused` (`Suspending` external stall) and never auto-resumes.
    pub fn enter_hold(&mut self, fault_reason: impl Into<String>) {
        if matches!(self.state, DispatchState::Stopped | DispatchState::Stopping) {
            return;
        }
        self.state = DispatchState::Holding;
        self.countdown_started_at_ms = -1.0;
        self.reason = fault_reason.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normal_starts_dispatching_when_verified() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        assert!(supervisor.may_dispatch(true, false));
        assert_eq!(supervisor.state(), DispatchState::Running);
        assert_eq!(supervisor.snapshot(0.0, true, false).reason, "running");
    }

    #[test]
    fn test_normal_auto_resumes_only_after_quiet_and_countdown() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // User mouse activity triggers implicit pause at t = 100
        supervisor.implicit_pause(PauseTrigger::MouseActivity, 100.0);
        assert!(!supervisor.may_dispatch(true, false));
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        // Before quiet required (3000ms), still paused
        supervisor.observe(
            100.0 + DispatchSupervisor::DEFAULT_QUIET_REQUIRED_MS - 1.0,
            true,
            false,
        );
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        // Exactly at quiet required -> enters ResumePending countdown
        supervisor.observe(
            100.0 + DispatchSupervisor::DEFAULT_QUIET_REQUIRED_MS,
            true,
            false,
        );
        assert_eq!(supervisor.state(), DispatchState::ResumePending);
        assert!(!supervisor.may_dispatch(true, false));

        // 1ms before countdown completion -> still ResumePending
        let cd_end = 100.0
            + DispatchSupervisor::DEFAULT_QUIET_REQUIRED_MS
            + DispatchSupervisor::DEFAULT_RESUME_COUNTDOWN_MS;
        supervisor.observe(cd_end - 1.0, true, false);
        assert!(!supervisor.may_dispatch(true, false));
        assert_eq!(supervisor.state(), DispatchState::ResumePending);

        // Countdown completes -> auto-resumed to Running
        supervisor.observe(cd_end, true, false);
        assert_eq!(supervisor.state(), DispatchState::Running);
        assert!(supervisor.may_dispatch(true, false));
        assert_eq!(supervisor.reason(), "auto-resumed");
    }

    #[test]
    fn test_explicit_pause_is_a_latch_that_observe_cannot_clear() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.explicit_pause(10.0);

        for t in (10..60_000).step_by(500) {
            supervisor.observe(t as f64, true, false);
            assert!(!supervisor.may_dispatch(true, false));
        }

        assert!(supervisor.explicit_latch());
        assert_eq!(supervisor.state(), DispatchState::ExplicitlyPaused);

        // Explicit resume clears the latch
        assert!(supervisor.resume(60_000.0, true, false));
        assert!(supervisor.may_dispatch(true, false));
        assert_eq!(supervisor.state(), DispatchState::Running);
    }

    #[test]
    fn test_safe_mode_never_auto_resumes_without_explicit_trigger() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Safe);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::FocusLost, 10.0);

        supervisor.observe(
            10.0 + DispatchSupervisor::DEFAULT_QUIET_REQUIRED_MS,
            true,
            false,
        );
        supervisor.observe(
            10.0 + DispatchSupervisor::DEFAULT_QUIET_REQUIRED_MS
                + DispatchSupervisor::DEFAULT_RESUME_COUNTDOWN_MS,
            true,
            false,
        );

        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);
        assert!(!supervisor.may_dispatch(true, false));

        assert!(supervisor.resume(20_000.0, true, false));
        assert!(supervisor.may_dispatch(true, false));
    }

    #[test]
    fn test_hard_stop_cannot_be_cleared_by_resume_or_observe() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.stop(10.0);

        for t in (10..60_000).step_by(250) {
            let t_f = t as f64;
            supervisor.observe(t_f, true, false);
            assert!(!supervisor.may_dispatch(true, false));
            assert!(!supervisor.resume(t_f, true, false));
        }

        assert_eq!(supervisor.state(), DispatchState::Stopped);
    }

    #[test]
    fn test_new_activity_during_countdown_restarts_quiet_window() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::MouseActivity, 100.0);

        supervisor.observe(3100.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ResumePending);

        // User moves mouse at t = 3200 during countdown!
        supervisor.implicit_pause(PauseTrigger::MouseActivity, 3200.0);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        // Quiet window restarted from 3200: at 3200 + 3000 = 6200 it enters ResumePending again
        supervisor.observe(
            3200.0 + DispatchSupervisor::DEFAULT_QUIET_REQUIRED_MS,
            true,
            false,
        );
        assert_eq!(supervisor.state(), DispatchState::ResumePending);
        assert!(!supervisor.may_dispatch(true, false));
    }

    #[test]
    fn test_verification_failure_restarts_quiet_and_blocks_resume() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::Loading, 100.0);

        // Verification fails at t = 10,000
        supervisor.observe(10_000.0, false, false);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);
        assert_eq!(supervisor.reason(), "verification-withheld");

        // Verification restored at 10,100 -> quiet window restarts from 10,100
        supervisor.observe(10_100.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        supervisor.observe(
            10_100.0 + DispatchSupervisor::DEFAULT_QUIET_REQUIRED_MS,
            true,
            false,
        );
        assert_eq!(supervisor.state(), DispatchState::ResumePending);

        // Recovery required suddenly turns true at t = 20,000 during countdown
        supervisor.observe(20_000.0, true, true);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);
        assert!(!supervisor.may_dispatch(true, true));
    }

    #[test]
    fn test_snapshot_countdown_and_quiet_telemetry() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::MouseActivity, 1000.0);

        let snap1 = supervisor.snapshot(2500.0, true, false);
        assert_eq!(snap1.quiet_elapsed_ms, 1500.0);
        assert_eq!(snap1.countdown_remaining_ms, 0.0);

        supervisor.observe(4000.0, true, false); // Quiet met at 4000
        assert_eq!(supervisor.state(), DispatchState::ResumePending);

        let snap2 = supervisor.snapshot(5000.0, true, false);
        assert_eq!(snap2.quiet_elapsed_ms, 4000.0);
        // 1000ms into 3000ms countdown -> 2000ms remaining
        assert_eq!(snap2.countdown_remaining_ms, 2000.0);
    }

    #[test]
    fn start_cannot_bypass_pause_countdown_or_hold() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::MouseActivity, 100.0);
        supervisor.start(200.0);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        supervisor.observe(3100.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ResumePending);
        supervisor.start(3200.0);
        assert_eq!(supervisor.state(), DispatchState::ResumePending);

        supervisor.enter_hold("watchdog-trip");
        supervisor.start(3300.0);
        assert_eq!(supervisor.state(), DispatchState::Holding);
        assert!(!supervisor.may_dispatch(true, false));
    }

    #[test]
    fn implicit_pause_cannot_overwrite_holding_fault_to_enable_auto_resume() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.enter_hold("missed-click");

        // External stalls must not demote Holding into ImplicitlyPaused.
        supervisor.implicit_pause(PauseTrigger::MouseActivity, 100.0);
        supervisor.implicit_pause(PauseTrigger::Loading, 200.0);
        supervisor.implicit_pause(PauseTrigger::FocusLost, 300.0);
        assert_eq!(supervisor.state(), DispatchState::Holding);

        supervisor.observe(100_000.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::Holding);
        assert!(!supervisor.may_dispatch(true, false));
    }

    #[test]
    fn sustained_loading_or_focus_loss_resets_quiet_window_until_cleared() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Sustained loading for 10 seconds with observe() called every tick.
        for t in (100..=10_100).step_by(500) {
            let t_f = t as f64;
            supervisor.implicit_pause(PauseTrigger::Loading, t_f);
            supervisor.observe(t_f, true, false);
            assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);
        }

        // Loading clears after t = 10_100; quiet window must still require full 3000ms.
        supervisor.observe(13_099.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);
        supervisor.observe(13_100.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ResumePending);
    }

    #[test]
    fn observe_fails_closed_on_nan_timestamps_and_windows() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::MouseActivity, 100.0);

        supervisor.observe(f64::NAN, true, false);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        supervisor.quiet_required_ms = f64::NAN;
        supervisor.observe(50_000.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);
    }

    #[test]
    fn normal_mode_resume_cannot_skip_implicit_pause_quiet_or_countdown() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::MouseActivity, 100.0);

        // Calling resume() during Normal-mode ImplicitlyPaused or ResumePending must not skip
        // the sustained quiet window or visible pre-resume countdown.
        assert!(!supervisor.resume(200.0, true, false));
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        supervisor.observe(3100.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ResumePending);
        assert!(!supervisor.resume(3200.0, true, false));
        assert_eq!(supervisor.state(), DispatchState::ResumePending);

        // Once countdown finishes via observe(), Normal mode resumes cleanly.
        supervisor.observe(6100.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::Running);
    }

    #[test]
    fn focus_loss_waits_up_to_one_minute_then_runs_countdown_and_resumes() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        assert_eq!(supervisor.focus_wait_timeout_ms, 60_000.0);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::FocusLost, 1_000.0);

        // Still unfocused at 30 s (< 60 s): stays ImplicitlyPaused waiting for focus.
        supervisor.observe(31_000.0, false, false);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);
        assert_eq!(supervisor.reason(), "waiting-for-focus");

        // Focus regained at 31.5 s -> <3s quiet stays ImplicitlyPaused -> at 34.5 s enters ResumePending -> at 37.5 s Running.
        supervisor.observe(31_500.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);
        supervisor.observe(34_500.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ResumePending);
        supervisor.observe(37_500.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::Running);
    }

    #[test]
    fn focus_loss_past_one_minute_latches_explicit_pause_fail_closed() {
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        supervisor.implicit_pause(PauseTrigger::FocusLost, 1_000.0);

        // Exceeds 60,000 ms focus-wait budget -> latches ExplicitlyPaused and never auto-resumes.
        supervisor.observe(61_000.0, false, false);
        assert_eq!(supervisor.state(), DispatchState::ExplicitlyPaused);
        assert!(supervisor.explicit_latch());
        assert_eq!(supervisor.reason(), "focus-wait-timeout");

        supervisor.observe(70_000.0, true, false);
        assert_eq!(supervisor.state(), DispatchState::ExplicitlyPaused);
        assert!(!supervisor.may_dispatch(true, false));
    }
}
