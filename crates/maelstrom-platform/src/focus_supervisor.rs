//! `focus_supervisor`: Window focus lock, focus snap-and-hold, and inverted safety manager.
//!
//! # Architecture & Safety Invariants (`docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md` & Game Domain)
//! 1. Window Snap & Hold:
//!    - Actively tracks the target client window (`WizardGraphicalClient.exe`).
//!    - Enforces focus lock during active automation, preventing uncommanded focus loss from interrupting navigation.
//! 2. Safety policy on persistent focus loss:
//!    - Default is `ImmediateSafeStop`: halt and release all keys, with no backwards step (owner
//!      decision 2026-12-02). The halt is an *implicit* `FocusLost` pause, not the explicit latch:
//!      `AGENTS.md` NORMAL mode resumes after focus returns, sustained quiet, a visible countdown
//!      and re-verification. `DispatchSupervisor::observe` latches only once its wait-for-focus
//!      budget (60 s default) runs out. Latching here made every alt-tab a dead stop, the failure
//!      the owner reported most often.
//!    - `HazardEvasiveRetreat` (a bounded backwards key pulse before halting) remains only as an
//!      explicit opt-in. Its premise, that standing still in open roam invites mob aggro, is
//!      unmeasured, and no evidence shows W101 moves on a posted key while unfocused.
//! 3. Graceful User Takeover:
//!    - If sustained user interaction is detected (mouse movement past the threshold), the
//!      supervisor yields at once without fighting the user: keys are released and dispatch takes
//!      an implicit `MouseActivity` pause. In NORMAL mode it resumes after 3 s of quiet and the
//!      countdown; in SAFE mode only an explicit resume continues. The hard-stop hotkey and Escape
//!      are handled elsewhere and stay latched.
//! 4. Abort Authorization:
//!    - Complete hard-stops/aborts are strictly restricted to:
//!      - Runaway bot watchdog trigger (erratic motion, stuck odometry, consecutive unverified frames).
//!      - Explicit user command (emergency stop hotkey, pause button).
//!      - Pre-established session budget expiration.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.input.focus-supervise",
        inputs: &["window-focus", "human-activity", "hotkey"],
        outputs: &["focus-verdict"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use std::sync::Mutex;

use crate::PlatformError;
use maelstrom_core::dispatch_supervisor::{DispatchSupervisor, PauseTrigger};

/// Safe abstraction for window focus inspection, snapping, and activation.
pub trait WindowFocusController: Send + Sync {
    /// Returns true if the target HWND is the currently active foreground window.
    fn is_foreground(&self, hwnd: u64) -> bool;

    /// Attempts to bring the target HWND to the foreground and set active input focus.
    fn snap_foreground(&self, hwnd: u64) -> Result<bool, PlatformError>;

    /// Returns true if the window handle is valid and still exists in the OS.
    fn is_valid_window(&self, hwnd: u64) -> bool;
}

/// Polls OS cursor position (`GetCursorPos`) and Escape key (`GetAsyncKeyState(VK_ESCAPE)`)
/// to detect live human mouse takeover or emergency stop requests.
#[derive(Debug, Default)]
pub struct OsHumanActivityProbe {
    last_cursor: Option<(i32, i32)>,
    threshold_px: i32,
}

impl OsHumanActivityProbe {
    pub fn new(threshold_px: i32) -> Self {
        Self {
            last_cursor: None,
            threshold_px: threshold_px.max(1),
        }
    }

    /// Returns `(mouse_moved, esc_pressed)` from the live OS cursor/keyboard state.
    pub fn poll(&mut self) -> (bool, bool) {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::POINT;
            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

            let mut pt = POINT::default();
            // SAFETY: `pt` is a valid stack `POINT` out-parameter; `GetAsyncKeyState(VK_ESCAPE)` is a read-only OS poll.
            let moved = if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                let prev = self.last_cursor.replace((pt.x, pt.y));
                prev.is_some_and(|(px, py)| {
                    (pt.x - px).abs() >= self.threshold_px || (pt.y - py).abs() >= self.threshold_px
                })
            } else {
                false
            };
            let esc = (unsafe { GetAsyncKeyState(0x1B) } as u16 & 0x8000) != 0;
            (moved, esc)
        }
        #[cfg(not(windows))]
        {
            (false, false)
        }
    }
}

/// RAII global emergency-stop hotkey registration (`RegisterHotKey` / `UnregisterHotKey`),
/// matching `ManualCaptureHost` (`Ctrl+Alt+S` or `F12`).
pub struct HardStopHotkeyGuard {
    id: i32,
    registered: bool,
}

impl HardStopHotkeyGuard {
    /// Registers a global hotkey (`modifiers`: Win32 `HOT_KEY_MODIFIERS`, `vk`: virtual key code).
    pub fn register(id: i32, modifiers: u32, vk: u32) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, HOT_KEY_MODIFIERS};
            // SAFETY: Thread-scoped hotkey registration (`None` HWND); balanced by `UnregisterHotKey` in `Drop`.
            unsafe { RegisterHotKey(None, id, HOT_KEY_MODIFIERS(modifiers), vk) }
                .map_err(|e| format!("RegisterHotKey(id={id}, vk=0x{vk:X}): {e}"))?;
            Ok(Self {
                id,
                registered: true,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (modifiers, vk);
            Ok(Self {
                id,
                registered: false,
            })
        }
    }

    pub fn is_registered(&self) -> bool {
        self.registered
    }

    /// Non-blocking check for `WM_HOTKEY` matching this guard's `id`.
    pub fn poll_triggered(&self) -> bool {
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY,
            };
            let mut msg = MSG::default();
            // SAFETY: Thread-local message queue peek for `WM_HOTKEY` only (`PM_REMOVE` drains matched hotkey).
            unsafe {
                if PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool() {
                    return msg.wParam.0 as i32 == self.id;
                }
            }
            false
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

impl Drop for HardStopHotkeyGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.registered {
            use windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
            // SAFETY: Balances `RegisterHotKey(None, self.id, ...)` when `self.registered` is true.
            unsafe {
                let _ = UnregisterHotKey(None, self.id);
            }
        }
    }
}

/// Native Windows focus controller using Win32 window management APIs.
#[cfg(windows)]
pub struct WindowsFocusController;

#[cfg(windows)]
impl WindowFocusController for WindowsFocusController {
    fn is_foreground(&self, hwnd: u64) -> bool {
        // SAFETY: `GetForegroundWindow` is a read-only Win32 query returning the active HWND or null.
        unsafe {
            let current = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
            current.0 as usize as u64 == hwnd
        }
    }

    fn snap_foreground(&self, hwnd: u64) -> Result<bool, PlatformError> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, SetForegroundWindow,
        };

        let target_hwnd = HWND(hwnd as isize as *mut std::ffi::c_void);

        // SAFETY: Standard Win32 foreground query/request on an opaque `HWND` value; invalid handles return false/no-op.
        unsafe {
            let fg_hwnd = GetForegroundWindow();
            if fg_hwnd.0 as usize as u64 == hwnd {
                return Ok(true);
            }

            let _ = BringWindowToTop(target_hwnd);
            let set_result = SetForegroundWindow(target_hwnd);

            Ok(set_result.as_bool())
        }
    }

    fn is_valid_window(&self, hwnd: u64) -> bool {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;
        let target_hwnd = HWND(hwnd as isize as *mut std::ffi::c_void);
        // SAFETY: `IsWindow` safely validates any arbitrary `HWND` value without dereferencing user pointers.
        unsafe { IsWindow(Some(target_hwnd)).as_bool() }
    }
}

/// Mock focus controller for offline simulation, unit testing, and determinism.
#[derive(Debug)]
pub struct MockFocusController {
    pub target_hwnd: Mutex<u64>,
    pub current_foreground: Mutex<u64>,
    pub snap_success: Mutex<bool>,
    pub snap_call_count: Mutex<usize>,
    pub valid_window: Mutex<bool>,
}

impl Default for MockFocusController {
    fn default() -> Self {
        Self {
            target_hwnd: Mutex::new(0x1001),
            current_foreground: Mutex::new(0x1001),
            snap_success: Mutex::new(true),
            snap_call_count: Mutex::new(0),
            valid_window: Mutex::new(true),
        }
    }
}

impl MockFocusController {
    pub fn new(target_hwnd: u64) -> Self {
        Self {
            target_hwnd: Mutex::new(target_hwnd),
            current_foreground: Mutex::new(target_hwnd),
            snap_success: Mutex::new(true),
            snap_call_count: Mutex::new(0),
            valid_window: Mutex::new(true),
        }
    }

    pub fn set_foreground(&self, hwnd: u64) {
        *self
            .current_foreground
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = hwnd;
    }

    pub fn set_snap_success(&self, success: bool) {
        *self.snap_success.lock().unwrap_or_else(|e| e.into_inner()) = success;
    }

    pub fn set_valid_window(&self, valid: bool) {
        *self.valid_window.lock().unwrap_or_else(|e| e.into_inner()) = valid;
    }

    pub fn snap_calls(&self) -> usize {
        *self
            .snap_call_count
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }
}

impl WindowFocusController for MockFocusController {
    fn is_foreground(&self, hwnd: u64) -> bool {
        *self
            .current_foreground
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            == hwnd
    }

    fn snap_foreground(&self, hwnd: u64) -> Result<bool, PlatformError> {
        let mut count = self
            .snap_call_count
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *count += 1;
        let success = *self.snap_success.lock().unwrap_or_else(|e| e.into_inner());
        if success {
            *self
                .current_foreground
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = hwnd;
        }
        Ok(success)
    }

    fn is_valid_window(&self, _hwnd: u64) -> bool {
        *self.valid_window.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// State of the Window Focus and Inverted Safety Supervisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusState {
    /// Window is in foreground; active automation permitted.
    ActiveLocked,
    /// Window lost foreground temporarily; actively re-snapping within grace tolerance.
    SnapHolding,
    /// User intentionally interacted; gentled pause granted without fighting the user.
    UserTakeover,
    /// Inverted safety active: executing retreat pulse away from hazards before stopping.
    EvasiveRetreat,
    /// Halted with all held keys released. After focus loss this is an implicit pause that
    /// resumes when focus returns; after an invalid window, budget expiry or watchdog it is latched.
    SafeHalt,
}

/// Policy for handling safety interruptions and focus loss.
#[derive(Debug, Clone, PartialEq)]
pub enum InvertedSafetyPolicy {
    /// Immediate halt and key release as an implicit `FocusLost` pause (auto-resumes in NORMAL).
    ImmediateSafeStop,
    /// Inverted safety: executes an evasive retreat pulse (e.g. S key) for duration before halting.
    HazardEvasiveRetreat {
        retreat_key_code: u32,
        retreat_duration_ms: f64,
    },
}

/// Configuration parameters for the Focus Supervisor.
#[derive(Debug, Clone, PartialEq)]
pub struct FocusSupervisorConfig {
    /// Whether to actively hold focus on the target client window.
    pub focus_lock_enabled: bool,
    /// Grace period (in ms) allowed to re-snap focus before declaring focus lost.
    pub snap_grace_ms: f64,
    /// Duration of sustained user interaction (in ms) required to confirm intentional takeover.
    pub user_takeover_threshold_ms: f64,
    /// Inverted safety policy when unexpected interruption occurs.
    pub inverted_safety: InvertedSafetyPolicy,
    /// Optional pre-established session budget (in ms).
    pub session_budget_ms: Option<f64>,
    /// Number of consecutive unverified or failed cycles before runaway watchdog triggers.
    pub runaway_cycle_threshold: usize,
}

impl Default for FocusSupervisorConfig {
    fn default() -> Self {
        Self {
            focus_lock_enabled: true,
            snap_grace_ms: 750.0,
            user_takeover_threshold_ms: 400.0,
            // Owner decision 2026-12-02: no backwards step on focus loss; stop and release all
            // keys. The only planned backwards move is stepping off the world gate after
            // arriving from the house, which belongs to the travel routine, not focus handling.
            inverted_safety: InvertedSafetyPolicy::ImmediateSafeStop,
            session_budget_ms: None,
            runaway_cycle_threshold: 20,
        }
    }
}

/// Evasive action instruction emitted during Inverted Safety retreat.
#[derive(Debug, Clone, PartialEq)]
pub struct EvasiveAction {
    pub key_code: u32,
    pub remaining_duration_ms: f64,
}

/// Output decision returned on each supervisor evaluation cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct FocusStepOutput {
    pub state: FocusState,
    pub may_actuate: bool,
    pub evasive_action: Option<EvasiveAction>,
    pub should_release_all: bool,
    pub reason: String,
}

/// Focus Supervisor managing window focus lock, user takeover, and inverted safety evasive actions.
#[derive(Debug)]
pub struct FocusSupervisor {
    config: FocusSupervisorConfig,
    target_hwnd: u64,
    state: FocusState,
    session_start_ms: f64,
    focus_lost_at_ms: Option<f64>,
    user_active_since_ms: Option<f64>,
    evasive_started_at_ms: Option<f64>,
    consecutive_runaway_cycles: usize,
    snap_attempts: usize,
    successful_snaps: usize,
    evasive_retreats_count: usize,
    user_takeovers_count: usize,
}

impl FocusSupervisor {
    pub fn new(target_hwnd: u64, config: FocusSupervisorConfig, start_time_ms: f64) -> Self {
        Self {
            config,
            target_hwnd,
            state: FocusState::ActiveLocked,
            session_start_ms: start_time_ms,
            focus_lost_at_ms: None,
            user_active_since_ms: None,
            evasive_started_at_ms: None,
            consecutive_runaway_cycles: 0,
            snap_attempts: 0,
            successful_snaps: 0,
            evasive_retreats_count: 0,
            user_takeovers_count: 0,
        }
    }

    pub fn state(&self) -> FocusState {
        self.state
    }

    pub fn config(&self) -> &FocusSupervisorConfig {
        &self.config
    }

    pub fn snap_attempts(&self) -> usize {
        self.snap_attempts
    }

    pub fn successful_snaps(&self) -> usize {
        self.successful_snaps
    }

    pub fn evasive_retreats_count(&self) -> usize {
        self.evasive_retreats_count
    }

    pub fn user_takeovers_count(&self) -> usize {
        self.user_takeovers_count
    }

    /// Primary evaluation step called each engine cycle.
    pub fn step(
        &mut self,
        now_ms: f64,
        user_active: bool,
        is_verified: bool,
        controller: &dyn WindowFocusController,
        supervisor: &mut DispatchSupervisor,
    ) -> FocusStepOutput {
        // 1. Check window validity
        if !controller.is_valid_window(self.target_hwnd) {
            self.state = FocusState::SafeHalt;
            supervisor.explicit_pause(now_ms);
            return FocusStepOutput {
                state: self.state,
                may_actuate: false,
                evasive_action: None,
                should_release_all: true,
                reason: "Target window handle is invalid or closed".into(),
            };
        }

        // 2. Check session budget expiration (if set)
        if let Some(budget) = self.config.session_budget_ms {
            if now_ms - self.session_start_ms >= budget {
                self.state = FocusState::SafeHalt;
                supervisor.explicit_pause(now_ms);
                return FocusStepOutput {
                    state: self.state,
                    may_actuate: false,
                    evasive_action: None,
                    should_release_all: true,
                    reason: "Session pre-established budget reached".into(),
                };
            }
        }

        // 3. Runaway bot watchdog check
        if !is_verified {
            self.consecutive_runaway_cycles += 1;
            if self.consecutive_runaway_cycles >= self.config.runaway_cycle_threshold {
                self.state = FocusState::SafeHalt;
                supervisor.stop(now_ms);
                return FocusStepOutput {
                    state: self.state,
                    may_actuate: false,
                    evasive_action: None,
                    should_release_all: true,
                    reason: "Runaway bot watchdog triggered: consecutive unverified cycles".into(),
                };
            }
        } else {
            self.consecutive_runaway_cycles = 0;
        }

        // 4. User Takeover detection
        if user_active {
            if let Some(start) = self.user_active_since_ms {
                if now_ms - start >= self.config.user_takeover_threshold_ms {
                    // Count a takeover once per episode; each further active tick refreshes the
                    // implicit pause so the quiet window starts only after the user stops.
                    if self.state != FocusState::UserTakeover {
                        self.user_takeovers_count += 1;
                    }
                    self.state = FocusState::UserTakeover;
                    supervisor.implicit_pause(PauseTrigger::MouseActivity, now_ms);
                    return FocusStepOutput {
                        state: self.state,
                        may_actuate: false,
                        evasive_action: None,
                        should_release_all: true,
                        reason: "User intentional takeover detected".into(),
                    };
                }
            } else {
                self.user_active_since_ms = Some(now_ms);
            }
        } else {
            self.user_active_since_ms = None;
        }

        // 5. Handle Evasive Retreat state if currently active
        if self.state == FocusState::EvasiveRetreat {
            if let InvertedSafetyPolicy::HazardEvasiveRetreat {
                retreat_key_code,
                retreat_duration_ms,
            } = self.config.inverted_safety
            {
                let start = self.evasive_started_at_ms.unwrap_or(now_ms);
                let elapsed = now_ms - start;
                if elapsed < retreat_duration_ms {
                    let remaining = retreat_duration_ms - elapsed;
                    return FocusStepOutput {
                        state: self.state,
                        may_actuate: false,
                        evasive_action: Some(EvasiveAction {
                            key_code: retreat_key_code,
                            remaining_duration_ms: remaining,
                        }),
                        should_release_all: false,
                        reason: format!(
                            "Executing hazard evasive retreat: {remaining:.1}ms remaining"
                        ),
                    };
                } else {
                    // Retreat complete -> Transition to safe halt
                    self.state = FocusState::SafeHalt;
                    supervisor.explicit_pause(now_ms);
                    return FocusStepOutput {
                        state: self.state,
                        may_actuate: false,
                        evasive_action: None,
                        should_release_all: true,
                        reason: "Hazard evasive retreat completed safely; entering safe halt"
                            .into(),
                    };
                }
            }
        }

        // 6. Check Foreground state
        let is_fg = controller.is_foreground(self.target_hwnd);

        if is_fg {
            self.focus_lost_at_ms = None;
            self.state = FocusState::ActiveLocked;

            FocusStepOutput {
                state: self.state,
                may_actuate: supervisor.may_dispatch(is_verified, false),
                evasive_action: None,
                should_release_all: false,
                reason: "Window active and locked in foreground".into(),
            }
        } else {
            // Target is NOT foreground
            supervisor.implicit_pause(PauseTrigger::FocusLost, now_ms);

            if self.config.focus_lock_enabled {
                let lost_time = *self.focus_lost_at_ms.get_or_insert(now_ms);
                let elapsed = now_ms - lost_time;

                if elapsed <= self.config.snap_grace_ms {
                    // Attempt focus snap
                    self.snap_attempts += 1;
                    if let Ok(true) = controller.snap_foreground(self.target_hwnd) {
                        self.successful_snaps += 1;
                        self.focus_lost_at_ms = None;
                        self.state = FocusState::ActiveLocked;

                        return FocusStepOutput {
                            state: self.state,
                            may_actuate: supervisor.may_dispatch(is_verified, false),
                            evasive_action: None,
                            should_release_all: false,
                            reason: "Focus re-snapped successfully".into(),
                        };
                    } else {
                        // Snap failed but still within grace period
                        self.state = FocusState::SnapHolding;
                        return FocusStepOutput {
                            state: self.state,
                            may_actuate: false,
                            evasive_action: None,
                            should_release_all: false,
                            reason: format!(
                                "Focus lost; snap-holding grace active ({:.1}ms elapsed)",
                                elapsed
                            ),
                        };
                    }
                }
            }

            // Grace period expired or focus lock disabled -> Inverted Safety trigger
            match self.config.inverted_safety {
                InvertedSafetyPolicy::HazardEvasiveRetreat {
                    retreat_key_code,
                    retreat_duration_ms,
                } => {
                    self.state = FocusState::EvasiveRetreat;
                    self.evasive_started_at_ms = Some(now_ms);
                    self.evasive_retreats_count += 1;

                    FocusStepOutput {
                        state: self.state,
                        may_actuate: false,
                        evasive_action: Some(EvasiveAction {
                            key_code: retreat_key_code,
                            remaining_duration_ms: retreat_duration_ms,
                        }),
                        should_release_all: false,
                        reason: "Focus lost beyond grace; triggering hazard evasive retreat".into(),
                    }
                }
                InvertedSafetyPolicy::ImmediateSafeStop => {
                    // The implicit `FocusLost` pause was set at the top of this branch. No explicit
                    // latch: `DispatchSupervisor::observe` resumes after focus returns (NORMAL) or
                    // latches itself when the wait-for-focus budget runs out.
                    self.state = FocusState::SafeHalt;

                    FocusStepOutput {
                        state: self.state,
                        may_actuate: false,
                        evasive_action: None,
                        should_release_all: true,
                        reason: "Focus lost beyond grace; keys released, waiting for focus".into(),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::{DispatchState, OperatingMode};

    #[test]
    fn test_active_locked_foreground_execution() {
        let controller = MockFocusController::new(0x1001);
        let config = FocusSupervisorConfig::default();
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(100.0);

        let mut focus_sup = FocusSupervisor::new(0x1001, config, 100.0);

        let out = focus_sup.step(100.0, false, true, &controller, &mut supervisor);
        assert_eq!(out.state, FocusState::ActiveLocked);
        assert!(out.may_actuate);
        assert!(!out.should_release_all);
        assert_eq!(out.evasive_action, None);
    }

    /// Owner decision 2026-12-02: by default, focus loss past the grace window stops and
    /// releases everything; it never emits a backwards key pulse.
    #[test]
    fn default_policy_stops_without_a_retreat_key_on_persistent_focus_loss() {
        let controller = MockFocusController::new(0x1001);
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(100.0);
        let mut focus_sup = FocusSupervisor::new(0x1001, FocusSupervisorConfig::default(), 100.0);
        controller.set_foreground(0x9999);
        controller.set_snap_success(false);

        let holding = focus_sup.step(150.0, false, true, &controller, &mut supervisor);
        assert_eq!(holding.state, FocusState::SnapHolding);
        let out = focus_sup.step(2_000.0, false, true, &controller, &mut supervisor);
        assert_eq!(out.state, FocusState::SafeHalt);
        assert_eq!(out.evasive_action, None);
        assert!(out.should_release_all);
        assert!(!out.may_actuate);
        assert_eq!(focus_sup.evasive_retreats_count(), 0);
    }

    #[test]
    fn test_snap_and_hold_recovers_focus() {
        let controller = MockFocusController::new(0x1001);
        let config = FocusSupervisorConfig {
            snap_grace_ms: 500.0,
            ..Default::default()
        };
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(100.0);

        let mut focus_sup = FocusSupervisor::new(0x1001, config, 100.0);

        // Target loses foreground temporarily to another window 0x9999
        controller.set_foreground(0x9999);
        controller.set_snap_success(true);

        let out = focus_sup.step(150.0, false, true, &controller, &mut supervisor);
        // Successfully re-snaps foreground on first attempt
        assert_eq!(out.state, FocusState::ActiveLocked);
        assert_eq!(focus_sup.snap_attempts(), 1);
        assert_eq!(focus_sup.successful_snaps(), 1);
        assert!(controller.is_foreground(0x1001));
    }

    #[test]
    fn test_inverted_safety_triggers_evasive_retreat_on_persistent_focus_loss() {
        let controller = MockFocusController::new(0x1001);
        let config = FocusSupervisorConfig {
            snap_grace_ms: 300.0,
            inverted_safety: InvertedSafetyPolicy::HazardEvasiveRetreat {
                retreat_key_code: 0x53,
                retreat_duration_ms: 200.0,
            },
            ..Default::default()
        };
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(100.0);

        let mut focus_sup = FocusSupervisor::new(0x1001, config, 100.0);

        // Window loses focus and cannot re-snap
        controller.set_foreground(0x9999);
        controller.set_snap_success(false);

        // 1. Within grace period -> SnapHolding
        let out1 = focus_sup.step(200.0, false, true, &controller, &mut supervisor);
        assert_eq!(out1.state, FocusState::SnapHolding);
        assert!(!out1.may_actuate);
        assert!(!out1.should_release_all);

        // 2. Beyond grace period (100ms -> 550ms = 450ms > 300ms) -> Triggers EvasiveRetreat
        let out2 = focus_sup.step(550.0, false, true, &controller, &mut supervisor);
        assert_eq!(out2.state, FocusState::EvasiveRetreat);
        assert_eq!(focus_sup.evasive_retreats_count(), 1);
        assert!(out2.evasive_action.is_some());
        let evasive = out2.evasive_action.unwrap();
        assert_eq!(evasive.key_code, 0x53);
        assert!(evasive.remaining_duration_ms > 0.0);

        // 3. Evasive retreat completes (550ms + 250ms = 800ms > 200ms duration) -> SafeHalt
        let out3 = focus_sup.step(800.0, false, true, &controller, &mut supervisor);
        assert_eq!(out3.state, FocusState::SafeHalt);
        assert!(out3.should_release_all);
        assert_eq!(out3.evasive_action, None);
    }

    #[test]
    fn test_user_takeover_detection_and_gentle_yield() {
        let controller = MockFocusController::new(0x1001);
        let config = FocusSupervisorConfig {
            user_takeover_threshold_ms: 300.0,
            ..Default::default()
        };
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(100.0);

        let mut focus_sup = FocusSupervisor::new(0x1001, config, 100.0);

        // User moves mouse at 100.0
        let out1 = focus_sup.step(100.0, true, true, &controller, &mut supervisor);
        assert_eq!(out1.state, FocusState::ActiveLocked);

        // User keeps moving mouse through 450.0 (350ms elapsed > 300ms threshold)
        let out2 = focus_sup.step(450.0, true, true, &controller, &mut supervisor);
        assert_eq!(out2.state, FocusState::UserTakeover);
        assert!(out2.should_release_all);
        assert!(!out2.may_actuate);
        assert_eq!(focus_sup.user_takeovers_count(), 1);
        // AGENTS.md NORMAL mode: a takeover is an implicit pause, never the explicit latch.
        assert!(!supervisor.explicit_latch());
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        // Still moving: the same takeover episode, counted once.
        let out3 = focus_sup.step(600.0, true, true, &controller, &mut supervisor);
        assert_eq!(out3.state, FocusState::UserTakeover);
        assert_eq!(focus_sup.user_takeovers_count(), 1);
    }

    /// Drives the focus supervisor and the dispatch supervisor the way `platform_runner` and the
    /// engine do each tick: focus step first, then `observe`.
    fn tick(
        focus_sup: &mut FocusSupervisor,
        supervisor: &mut DispatchSupervisor,
        controller: &MockFocusController,
        now_ms: f64,
        user_active: bool,
        verified: bool,
    ) -> FocusStepOutput {
        let out = focus_sup.step(now_ms, user_active, verified, controller, supervisor);
        supervisor.observe(now_ms, verified, false);
        out
    }

    /// The owner's most repeated complaint: hand control back and Maelstrom never continues.
    /// After a takeover, 3 s of quiet plus the 3 s countdown resumes dispatch with no operator.
    #[test]
    fn takeover_resumes_after_quiet_and_countdown_in_normal_mode() {
        let controller = MockFocusController::new(0x1001);
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        let mut focus_sup = FocusSupervisor::new(0x1001, FocusSupervisorConfig::default(), 0.0);

        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            0.0,
            true,
            true,
        );
        let taken = tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            500.0,
            true,
            true,
        );
        assert_eq!(taken.state, FocusState::UserTakeover);
        assert!(taken.should_release_all);

        // User lets go at 500 ms. Quiet window (3 s) then countdown (3 s): not before 6.5 s.
        let waiting = tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            3_600.0,
            false,
            true,
        );
        assert!(!waiting.may_actuate);
        assert_eq!(supervisor.state(), DispatchState::ResumePending);
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            6_700.0,
            false,
            true,
        );
        assert_eq!(supervisor.state(), DispatchState::Running);
        let resumed = tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            6_750.0,
            false,
            true,
        );
        assert_eq!(resumed.state, FocusState::ActiveLocked);
        assert!(resumed.may_actuate);
    }

    /// Focus lost past the snap grace releases keys and waits; when focus returns, dispatch
    /// resumes after quiet and the countdown instead of staying latched.
    #[test]
    fn focus_loss_past_grace_waits_then_resumes_when_focus_returns() {
        let controller = MockFocusController::new(0x1001);
        controller.set_snap_success(false);
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        let mut focus_sup = FocusSupervisor::new(0x1001, FocusSupervisorConfig::default(), 0.0);

        controller.set_foreground(0x9999);
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            100.0,
            false,
            true,
        );
        let halted = tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            2_000.0,
            false,
            true,
        );
        assert_eq!(halted.state, FocusState::SafeHalt);
        assert!(halted.should_release_all);
        assert!(!supervisor.explicit_latch());

        // Still unfocused 10 s later: still waiting, never resumed.
        let still = tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            12_000.0,
            false,
            true,
        );
        assert!(!still.may_actuate);
        assert_eq!(supervisor.state(), DispatchState::ImplicitlyPaused);

        // Owner clicks back into the game at 12 s.
        controller.set_foreground(0x1001);
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            12_100.0,
            false,
            true,
        );
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            15_100.0,
            false,
            true,
        );
        assert_eq!(supervisor.state(), DispatchState::ResumePending);
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            18_200.0,
            false,
            true,
        );
        let back = tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            18_250.0,
            false,
            true,
        );
        assert_eq!(back.state, FocusState::ActiveLocked);
        assert!(back.may_actuate);
    }

    /// SAFE mode keeps its rule: no automatic resume after focus loss.
    #[test]
    fn safe_mode_does_not_auto_resume_after_focus_returns() {
        let controller = MockFocusController::new(0x1001);
        controller.set_snap_success(false);
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Safe);
        supervisor.start(0.0);
        let mut focus_sup = FocusSupervisor::new(0x1001, FocusSupervisorConfig::default(), 0.0);

        controller.set_foreground(0x9999);
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            100.0,
            false,
            true,
        );
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            2_000.0,
            false,
            true,
        );
        controller.set_foreground(0x1001);
        let out = tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            30_000.0,
            false,
            true,
        );
        assert!(!out.may_actuate);
        assert!(supervisor.resume(30_000.0, true, false));
    }

    /// The wait is bounded: unfocused and unverified past the 60 s budget, the dispatch
    /// supervisor latches itself, so a lost client does not wait forever.
    #[test]
    fn unverified_focus_loss_latches_after_the_wait_budget() {
        let controller = MockFocusController::new(0x1001);
        controller.set_snap_success(false);
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        let mut focus_sup = FocusSupervisor::new(0x1001, FocusSupervisorConfig::default(), 0.0);

        controller.set_foreground(0x9999);
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            100.0,
            false,
            false,
        );
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            30_000.0,
            false,
            false,
        );
        assert!(!supervisor.explicit_latch());
        tick(
            &mut focus_sup,
            &mut supervisor,
            &controller,
            61_000.0,
            false,
            false,
        );
        assert!(supervisor.explicit_latch());
        assert_eq!(supervisor.state(), DispatchState::ExplicitlyPaused);
    }

    #[test]
    fn test_runaway_bot_watchdog_hard_stop() {
        let controller = MockFocusController::new(0x1001);
        let config = FocusSupervisorConfig {
            runaway_cycle_threshold: 3,
            ..Default::default()
        };
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(100.0);

        let mut focus_sup = FocusSupervisor::new(0x1001, config, 100.0);

        // Cycles without verification
        focus_sup.step(110.0, false, false, &controller, &mut supervisor);
        focus_sup.step(120.0, false, false, &controller, &mut supervisor);
        let out3 = focus_sup.step(130.0, false, false, &controller, &mut supervisor);

        assert_eq!(out3.state, FocusState::SafeHalt);
        assert!(out3.should_release_all);
        assert!(out3.reason.contains("Runaway bot watchdog triggered"));
    }

    #[test]
    fn test_session_budget_orderly_completion() {
        let controller = MockFocusController::new(0x1001);
        let config = FocusSupervisorConfig {
            session_budget_ms: Some(1000.0),
            ..Default::default()
        };
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(100.0);

        let mut focus_sup = FocusSupervisor::new(0x1001, config, 100.0);

        let out = focus_sup.step(1200.0, false, true, &controller, &mut supervisor);
        assert_eq!(out.state, FocusState::SafeHalt);
        assert!(out.should_release_all);
        assert!(out
            .reason
            .contains("Session pre-established budget reached"));
    }
}
