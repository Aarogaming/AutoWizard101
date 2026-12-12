//! `safe_input_actuator`: State-tracking, fail-safe input actuator enforcing
//! single-owner input lease authority, foreground focus validation, and guaranteed cleanup.
//!
//! # Safety Invariants (`W101_CLIENT_SIDE_EXCEPTION_20261110.md` & `AGENTS.md`)
//! 1. Single Input Ownership: Actuation may require an active, unexpired `InputLeaseToken`.
//! 2. Latch Tracking: All physical `KeyDown` and `MouseDown` inputs are tracked in memory.
//! 3. Cleanup: `release_all_held()` emits a matching `KeyUp`/`MouseUp` for every active input
//!    latch across pauses, mode transitions, or process exits. A release the backend rejects
//!    stays latched and is returned as an error, so cleanup checks never pass over a stuck input.
//! 4. Foreground Guarding: Optional foreground window verification immediately halts dispatch
//!    and triggers emergency cleanup if the client window loses OS focus.
//! 5. Drop Safety: Dropping an actuator with held keys automatically releases them.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maelstrom_core::capability_token::InputLeaseToken;
use maelstrom_core::InputEvent;

use crate::{InputActuator, PlatformError};

#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, PostMessageW, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

/// Long-hover click timings that ran qualified on Minecraft Bedrock's title screen
/// (`MC-MENU-HOP-20261207`, LIVE_QUALIFICATION_RECORD.md): three 1-2 px moves about 200 ms
/// apart, a 200 ms settle, then the button held 120 ms. A short hover only highlighted the
/// button in that run.
pub const HOVER_WIGGLE_GAP_MS: u64 = 200;
/// Settle after the last hover move, before the button goes down.
pub const HOVER_SETTLE_MS: u64 = 200;
/// Button hold for the long-hover click.
pub const HOVER_CLICK_HOLD_MS: u64 = 120;

/// Standard movement, camera, modifier, interact, and Escape virtual-key codes verified during
/// live host teardown and `cleanup-verify` OS checks (`W/A/S/D`, arrows, `Space`, `Shift`,
/// `Ctrl`, `Alt`, `X`, `Escape`).
pub const DEFAULT_GAMEPLAY_CLEANUP_VKS: &[u32] = &[
    0x57, 0x41, 0x53, 0x44, // W, A, S, D
    0x25, 0x26, 0x27, 0x28, // Left, Up, Right, Down
    0x20, 0x10, 0x11, 0x12, // Space, Shift, Ctrl, Alt
    0x58, 0x1B, // X (interact), Escape
];

/// Abstraction for low-level OS window message delivery.
pub trait RawInputBackend: Send + Sync {
    fn post_key_down(&self, hwnd: u64, key_code: u32) -> Result<(), PlatformError>;
    fn post_key_up(&self, hwnd: u64, key_code: u32) -> Result<(), PlatformError>;
    fn post_mouse_move(&self, hwnd: u64, x: i32, y: i32) -> Result<(), PlatformError>;
    fn post_mouse_down(&self, hwnd: u64, button: u8, x: i32, y: i32) -> Result<(), PlatformError>;
    fn post_mouse_up(&self, hwnd: u64, button: u8, x: i32, y: i32) -> Result<(), PlatformError>;
    fn post_relative_mouse_delta(
        &self,
        _hwnd: u64,
        _dx: i32,
        _dy: i32,
    ) -> Result<(), PlatformError> {
        Err(PlatformError::ActuationFailed(
            "relative mouse delta not supported by this RawInputBackend".into(),
        ))
    }
    fn is_window_foreground(&self, hwnd: u64) -> bool;
    /// Whether this backend can send `key_code` at all. The actuator checks it before marking a
    /// key held: a key that can never be sent would otherwise stay "held" with no possible
    /// release, so the lease could not be released (P-14, 2026-12-09, F13 had no scan code).
    fn can_send_key(&self, _key_code: u32) -> bool {
        true
    }
}

/// Dual-dispatch mode separating hardware scan codes (`Locomotion`/`RawGame`) from
/// virtual keys (`Desktop`/`TextEntry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyDispatchMode {
    #[default]
    VirtualKey,
    ScanCode,
}

/// Hardware Set-1 scan code + Win32 extended-key flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanCodeDescriptor {
    pub scancode: u16,
    pub extended: bool,
}

/// Maps common Win32 Virtual-Key codes to Set-1 hardware scan codes and extended flags.
pub fn vk_to_scancode(vk: u32) -> Option<ScanCodeDescriptor> {
    let (scancode, extended) = match vk {
        0x1B => (0x01, false),        // Escape
        0x31 => (0x02, false),        // 1
        0x32 => (0x03, false),        // 2
        0x33 => (0x04, false),        // 3
        0x34 => (0x05, false),        // 4
        0x09 => (0x0F, false),        // Tab
        0x51 => (0x10, false),        // Q
        0x57 => (0x11, false),        // W
        0x45 => (0x12, false),        // E
        0x52 => (0x13, false),        // R
        0x0D => (0x1C, false),        // Enter
        0xA2 | 0x11 => (0x1D, false), // LCtrl
        0xA3 => (0x1D, true),         // RCtrl
        0x41 => (0x1E, false),        // A
        0x53 => (0x1F, false),        // S
        0x44 => (0x20, false),        // D
        0x46 => (0x21, false),        // F
        0xA0 | 0x10 => (0x2A, false), // LShift
        0xA1 => (0x36, false),        // RShift
        0x58 => (0x2D, false),        // X
        0xA4 | 0x12 => (0x38, false), // LAlt
        0xA5 => (0x38, true),         // RAlt
        0x20 => (0x39, false),        // Space
        0x26 => (0x48, true),         // Up
        0x25 => (0x4B, true),         // Left
        0x27 => (0x4D, true),         // Right
        0x28 => (0x50, true),         // Down
        0x2D => (0x52, true),         // Insert
        0x2E => (0x53, true),         // Delete
        0x24 => (0x47, true),         // Home
        0x23 => (0x4F, true),         // End
        _ => return None,
    };
    Some(ScanCodeDescriptor { scancode, extended })
}

/// Encodes repeat count, hardware scan code, extended-key bit, and release bits into `LPARAM`.
pub fn lparam_for_key(vk: u32, release: bool) -> isize {
    let mut lp: usize = 1;
    if let Some(desc) = vk_to_scancode(vk) {
        lp |= (desc.scancode as usize) << 16;
        if desc.extended {
            lp |= 1usize << 24;
        }
    }
    if release {
        lp |= 0xC000_0000;
    }
    lp as isize
}

/// Snapshot of leaked modifier/toggle state neutralized before acquiring `GameInputLease`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PreLeaseModifierState {
    pub caps_lock_active: bool,
    pub num_lock_active: bool,
    pub alt_held: bool,
    pub shift_held: bool,
    pub ctrl_held: bool,
}

impl PreLeaseModifierState {
    /// Returns the list of modifier VKs that must be released before actuation starts.
    pub fn neutralizer_releases(&self) -> Vec<u32> {
        let mut releases = Vec::new();
        if self.alt_held {
            releases.push(0x12);
        }
        if self.shift_held {
            releases.push(0x10);
        }
        if self.ctrl_held {
            releases.push(0x11);
        }
        releases
    }
}

/// Native Windows hardware input dispatch backend via Win32 `SendInput`
/// using physical scan codes (`KEYEVENTF_SCANCODE`), `KEYEVENTF_EXTENDEDKEY`,
/// and a caller-supplied `dwExtraInfo` tag for LL-hook self-exemption.
#[cfg(windows)]
#[derive(Debug, Default, Clone, Copy)]
pub struct SendInputScanCodeBackend {
    pub injection_tag: usize,
}

#[cfg(windows)]
impl SendInputScanCodeBackend {
    pub fn new(injection_tag: usize) -> Self {
        Self { injection_tag }
    }

    /// Queries the physical OS async key state (`GetAsyncKeyState`) for `vk`.
    pub fn is_vk_held_os(vk: i32) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        // SAFETY: `GetAsyncKeyState` is a stateless read-only Win32 key-state query; bit 15 (`0x8000`) = held.
        (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
    }

    fn send_key(&self, key_code: u32, release: bool) -> Result<(), PlatformError> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
            KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, VIRTUAL_KEY,
        };

        let desc = vk_to_scancode(key_code).ok_or_else(|| {
            PlatformError::ActuationFailed(format!(
                "No scan code mapping for virtual key 0x{key_code:X}"
            ))
        })?;
        let mut flags = KEYEVENTF_SCANCODE;
        if desc.extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if release {
            flags |= KEYEVENTF_KEYUP;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: desc.scancode,
                    dwFlags: KEYBD_EVENT_FLAGS(flags.0),
                    time: 0,
                    dwExtraInfo: self.injection_tag,
                },
            },
        };
        // SAFETY: Single `INPUT` struct has exact `size_of::<INPUT>()` stride and `self.injection_tag` for LL exemption.
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        if sent != 1 {
            return Err(PlatformError::ActuationFailed(
                "SendInput keyboard event was rejected by Windows".into(),
            ));
        }
        Ok(())
    }

    /// Runs `f` with this thread in per-monitor-v2 DPI awareness, then restores the previous
    /// context. The host process is DPI-unaware, so `ClientToScreen` and `GetSystemMetrics`
    /// return 96-dpi logical values on a scaled display while window capture frames are physical
    /// pixels; on the owner's 125% display a P49 click at frame (746, 890) landed at physical
    /// (932, 1112), below the menu. Thread-scoped so nothing else in the process changes.
    fn with_physical_pixels<T>(f: impl FnOnce() -> T) -> T {
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        // SAFETY: Sets and then restores this thread's own DPI context; no pointers involved.
        let prev =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let out = f();
        if !prev.0.is_null() {
            // SAFETY: Restores the context returned above.
            unsafe { SetThreadDpiAwarenessContext(prev) };
        }
        out
    }

    /// Converts a window-capture frame pixel to a physical client pixel of `hwnd`. Window capture
    /// frames cover the DWM extended frame bounds (title bar included: 29 px at 125% in P49),
    /// so the client origin's offset inside those bounds is subtracted. `None` if either query
    /// fails.
    pub fn capture_frame_to_client(hwnd: u64, x: i32, y: i32) -> Option<(i32, i32)> {
        use windows::Win32::Foundation::{HWND, POINT, RECT};
        use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        let h = HWND(hwnd as usize as _);
        Self::with_physical_pixels(|| {
            let mut frame = RECT::default();
            let mut origin = POINT::default();
            // SAFETY: Valid out-pointers with their exact size; an invalid HWND fails cleanly.
            unsafe {
                DwmGetWindowAttribute(
                    h,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&mut frame as *mut RECT).cast(),
                    std::mem::size_of::<RECT>() as u32,
                )
                .ok()?;
                if !ClientToScreen(h, &mut origin).as_bool() {
                    return None;
                }
            }
            Some((x - (origin.x - frame.left), y - (origin.y - frame.top)))
        })
    }

    /// Sends one tagged `SendInput` mouse event (`flags`, `dx`, `dy`).
    fn send_mouse(
        &self,
        flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS,
        dx: i32,
        dy: i32,
    ) -> Result<(), PlatformError> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEINPUT,
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: self.injection_tag,
                },
            },
        };
        // SAFETY: Single `INPUT` struct has exact `size_of::<INPUT>()` stride and `self.injection_tag` for LL exemption.
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        if sent != 1 {
            return Err(PlatformError::ActuationFailed(
                "SendInput mouse event was rejected by Windows".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(windows)]
impl RawInputBackend for SendInputScanCodeBackend {
    fn post_key_down(&self, _hwnd: u64, key_code: u32) -> Result<(), PlatformError> {
        self.send_key(key_code, false)
    }

    fn post_key_up(&self, _hwnd: u64, key_code: u32) -> Result<(), PlatformError> {
        self.send_key(key_code, true)
    }

    /// Moves the real cursor to client `(x, y)` of `hwnd` with one tagged absolute `SendInput`
    /// move. Posted `WM_MOUSEMOVE` (what this used to forward to) is ignored by Minecraft
    /// Bedrock: P49 (2026-12-09) hovered nothing and clicked nothing until the input was real,
    /// which is what the qualified `MC-MENU-HOP-20261207` example sent. Absolute coordinates are
    /// normalized to 0..=65535 across the virtual desktop (`MOUSEEVENTF_VIRTUALDESK`).
    fn post_mouse_move(&self, hwnd: u64, x: i32, y: i32) -> Result<(), PlatformError> {
        use windows::Win32::Foundation::{HWND, POINT};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        let mut pt = POINT { x, y };
        // `x, y` are physical client pixels; both queries run in physical pixels so they agree.
        // SAFETY: `pt` is a valid out-pointer; an invalid HWND makes the call fail without side
        // effects. `GetSystemMetrics` is a read-only query.
        let (vx, vy, vw, vh) = Self::with_physical_pixels(|| unsafe {
            if !ClientToScreen(HWND(hwnd as usize as _), &mut pt).as_bool() {
                return Err(PlatformError::ActuationFailed(
                    "ClientToScreen failed; no cursor move sent".into(),
                ));
            }
            Ok((
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            ))
        })?;
        if vw < 2 || vh < 2 {
            return Err(PlatformError::ActuationFailed(
                "virtual desktop has no size; no cursor move sent".into(),
            ));
        }
        let norm = |p: i32, origin: i32, span: i32| {
            (i64::from(p - origin) * 65_535 / i64::from(span - 1)).clamp(0, 65_535) as i32
        };
        self.send_mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            norm(pt.x, vx, vw),
            norm(pt.y, vy, vh),
        )
    }

    /// Real tagged button press at the current cursor (placed by `post_mouse_move`). Button
    /// numbering matches the posted backend: 2 right, 3 middle, anything else left.
    fn post_mouse_down(
        &self,
        _hwnd: u64,
        button: u8,
        _x: i32,
        _y: i32,
    ) -> Result<(), PlatformError> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_RIGHTDOWN,
        };
        let flags = match button {
            2 => MOUSEEVENTF_RIGHTDOWN,
            3 => MOUSEEVENTF_MIDDLEDOWN,
            _ => MOUSEEVENTF_LEFTDOWN,
        };
        self.send_mouse(flags, 0, 0)
    }

    /// Real tagged button release; same numbering as `post_mouse_down`.
    fn post_mouse_up(&self, _hwnd: u64, button: u8, _x: i32, _y: i32) -> Result<(), PlatformError> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTUP,
        };
        let flags = match button {
            2 => MOUSEEVENTF_RIGHTUP,
            3 => MOUSEEVENTF_MIDDLEUP,
            _ => MOUSEEVENTF_LEFTUP,
        };
        self.send_mouse(flags, 0, 0)
    }

    fn post_relative_mouse_delta(&self, _hwnd: u64, dx: i32, dy: i32) -> Result<(), PlatformError> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT,
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE,
                    time: 0,
                    dwExtraInfo: self.injection_tag,
                },
            },
        };
        // SAFETY: Single `INPUT` struct has exact `size_of::<INPUT>()` stride and `self.injection_tag` for LL exemption.
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        if sent != 1 {
            return Err(PlatformError::ActuationFailed(
                "SendInput relative mouse delta rejected by Windows".into(),
            ));
        }
        Ok(())
    }

    fn is_window_foreground(&self, hwnd: u64) -> bool {
        WindowsRawBackend.is_window_foreground(hwnd)
    }

    fn can_send_key(&self, key_code: u32) -> bool {
        vk_to_scancode(key_code).is_some()
    }
}

/// Native Windows OS message dispatch backend via Win32 `PostMessageW`.
#[cfg(windows)]
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsRawBackend;

#[cfg(windows)]
impl RawInputBackend for WindowsRawBackend {
    fn post_key_down(&self, hwnd: u64, key_code: u32) -> Result<(), PlatformError> {
        let hwnd_val = HWND(hwnd as usize as _);
        // SAFETY: Value-encoded `WM_KEYDOWN` posted asynchronously to `hwnd_val` without pointer aliasing.
        unsafe {
            PostMessageW(
                Some(hwnd_val),
                WM_KEYDOWN,
                WPARAM(key_code as usize),
                LPARAM(0),
            )
            .map_err(|e| PlatformError::ActuationFailed(format!("PostMessageW WM_KEYDOWN: {e}")))?;
        }
        Ok(())
    }

    fn post_key_up(&self, hwnd: u64, key_code: u32) -> Result<(), PlatformError> {
        let hwnd_val = HWND(hwnd as usize as _);
        // SAFETY: Value-encoded `WM_KEYUP` (`0xC0000001` transition+prev flags) posted to `hwnd_val`.
        unsafe {
            PostMessageW(
                Some(hwnd_val),
                WM_KEYUP,
                WPARAM(key_code as usize),
                LPARAM(0xC0000001), // transition state = 1, previous state = 1
            )
            .map_err(|e| PlatformError::ActuationFailed(format!("PostMessageW WM_KEYUP: {e}")))?;
        }
        Ok(())
    }

    fn post_mouse_move(&self, hwnd: u64, x: i32, y: i32) -> Result<(), PlatformError> {
        let hwnd_val = HWND(hwnd as usize as _);
        let lparam = ((y as isize) << 16) | ((x as isize) & 0xFFFF);
        // SAFETY: Value-encoded client `(x, y)` posted via `PostMessageW`.
        unsafe {
            PostMessageW(Some(hwnd_val), WM_MOUSEMOVE, WPARAM(0), LPARAM(lparam)).map_err(|e| {
                PlatformError::ActuationFailed(format!("PostMessageW WM_MOUSEMOVE: {e}"))
            })?;
        }
        Ok(())
    }

    fn post_mouse_down(&self, hwnd: u64, button: u8, x: i32, y: i32) -> Result<(), PlatformError> {
        let hwnd_val = HWND(hwnd as usize as _);
        let lparam = ((y as isize) << 16) | ((x as isize) & 0xFFFF);
        let (msg, wparam) = match button {
            2 => (WM_RBUTTONDOWN, 0x0002usize), // 1-based Right -> MK_RBUTTON
            3 => (WM_MBUTTONDOWN, 0x0010usize), // 1-based Middle -> MK_MBUTTON
            _ => (WM_LBUTTONDOWN, 0x0001usize), // 0 or 1 -> Left (MK_LBUTTON)
        };
        // SAFETY: Value-encoded mouse button down posted via `PostMessageW`.
        unsafe {
            PostMessageW(Some(hwnd_val), msg, WPARAM(wparam), LPARAM(lparam)).map_err(|e| {
                PlatformError::ActuationFailed(format!("PostMessageW mouse down: {e}"))
            })?;
        }
        Ok(())
    }

    fn post_mouse_up(&self, hwnd: u64, button: u8, x: i32, y: i32) -> Result<(), PlatformError> {
        let hwnd_val = HWND(hwnd as usize as _);
        let lparam = ((y as isize) << 16) | ((x as isize) & 0xFFFF);
        let msg = match button {
            2 => WM_RBUTTONUP,
            3 => WM_MBUTTONUP,
            _ => WM_LBUTTONUP,
        };
        // SAFETY: Value-encoded mouse button up posted via `PostMessageW`.
        unsafe {
            PostMessageW(Some(hwnd_val), msg, WPARAM(0), LPARAM(lparam)).map_err(|e| {
                PlatformError::ActuationFailed(format!("PostMessageW mouse up: {e}"))
            })?;
        }
        Ok(())
    }

    fn is_window_foreground(&self, hwnd: u64) -> bool {
        // SAFETY: `GetForegroundWindow` is a read-only Win32 query returning the foreground HWND or null.
        let foreground = unsafe { GetForegroundWindow() };
        (foreground.0 as usize as u64) == hwnd
    }
}

/// Recorded raw OS event for mock inspection and offline replay testing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockRawEvent {
    KeyDown {
        hwnd: u64,
        key_code: u32,
    },
    KeyUp {
        hwnd: u64,
        key_code: u32,
    },
    MouseMove {
        hwnd: u64,
        x: i32,
        y: i32,
    },
    MouseDown {
        hwnd: u64,
        button: u8,
        x: i32,
        y: i32,
    },
    MouseUp {
        hwnd: u64,
        button: u8,
        x: i32,
        y: i32,
    },
    RelativeMouseMove {
        hwnd: u64,
        dx: i32,
        dy: i32,
    },
}

/// Thread-safe in-memory mock backend for offline testing, verification, and headless environments.
#[derive(Debug, Default)]
pub struct MockRawBackend {
    pub events: Mutex<Vec<MockRawEvent>>,
    pub foreground_hwnd: Mutex<Option<u64>>,
    pub fail_next_dispatch: Mutex<bool>,
}

impl MockRawBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_foreground(&self, hwnd: Option<u64>) {
        *self
            .foreground_hwnd
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = hwnd;
    }

    pub fn set_fail_next(&self, fail: bool) {
        *self
            .fail_next_dispatch
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = fail;
    }

    pub fn recorded_events(&self) -> Vec<MockRawEvent> {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn clear_events(&self) {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn check_failure(&self) -> Result<(), PlatformError> {
        let mut fail_lock = self
            .fail_next_dispatch
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *fail_lock {
            *fail_lock = false;
            Err(PlatformError::ActuationFailed(
                "Injected mock dispatch failure".into(),
            ))
        } else {
            Ok(())
        }
    }
}

impl RawInputBackend for MockRawBackend {
    fn post_key_down(&self, hwnd: u64, key_code: u32) -> Result<(), PlatformError> {
        self.check_failure()?;
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MockRawEvent::KeyDown { hwnd, key_code });
        Ok(())
    }

    fn post_key_up(&self, hwnd: u64, key_code: u32) -> Result<(), PlatformError> {
        self.check_failure()?;
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MockRawEvent::KeyUp { hwnd, key_code });
        Ok(())
    }

    fn post_mouse_move(&self, hwnd: u64, x: i32, y: i32) -> Result<(), PlatformError> {
        self.check_failure()?;
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MockRawEvent::MouseMove { hwnd, x, y });
        Ok(())
    }

    fn post_mouse_down(&self, hwnd: u64, button: u8, x: i32, y: i32) -> Result<(), PlatformError> {
        self.check_failure()?;
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MockRawEvent::MouseDown { hwnd, button, x, y });
        Ok(())
    }

    fn post_mouse_up(&self, hwnd: u64, button: u8, x: i32, y: i32) -> Result<(), PlatformError> {
        self.check_failure()?;
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MockRawEvent::MouseUp { hwnd, button, x, y });
        Ok(())
    }

    fn post_relative_mouse_delta(&self, hwnd: u64, dx: i32, dy: i32) -> Result<(), PlatformError> {
        self.check_failure()?;
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MockRawEvent::RelativeMouseMove { hwnd, dx, dy });
        Ok(())
    }

    fn is_window_foreground(&self, hwnd: u64) -> bool {
        self.foreground_hwnd
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map_or(true, |f| f == hwnd)
    }
}

/// Configuration settings for the fail-safe input actuator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeActuatorConfig {
    /// Enforces that the target window must hold OS foreground focus before any dispatch.
    pub enforce_foreground: bool,
    /// Automatically releases all held inputs on any dispatch error or focus loss.
    pub auto_release_on_error: bool,
    /// Minimum sleep duration clamp (ms) to avoid CPU thread starvation.
    pub min_sleep_clamp_ms: u64,
    /// Soft-coded wait-for-focus budget (ms) before failing closed (default 60,000 ms = 1 minute).
    pub wait_for_focus_timeout_ms: u64,
    /// Soft-coded pre-dispatch countdown (ms) after focus is held before operating (default 3,000 ms).
    pub pre_dispatch_countdown_ms: u64,
}

impl SafeActuatorConfig {
    /// Default 1-minute (60,000 ms) wait-for-focus timeout before failing closed.
    pub const DEFAULT_WAIT_FOR_FOCUS_TIMEOUT_MS: u64 = 60_000;
    /// Default 3-second (3,000 ms) pre-dispatch countdown once foreground focus is confirmed.
    pub const DEFAULT_PRE_DISPATCH_COUNTDOWN_MS: u64 = 3_000;
}

impl Default for SafeActuatorConfig {
    fn default() -> Self {
        Self {
            // Fail closed by default (AGENTS.md & E-005e): require OS foreground focus on the
            // target window before dispatching physical input.
            enforce_foreground: true,
            auto_release_on_error: true,
            min_sleep_clamp_ms: 1,
            wait_for_focus_timeout_ms: Self::DEFAULT_WAIT_FOR_FOCUS_TIMEOUT_MS,
            pre_dispatch_countdown_ms: Self::DEFAULT_PRE_DISPATCH_COUNTDOWN_MS,
        }
    }
}

/// Internal tracked input state.
#[derive(Debug, Default)]
struct InputTrackerState {
    held_keys: HashSet<u32>,
    held_mouse_buttons: HashSet<u8>,
    cursor_pos: (i32, i32),
    total_dispatched: u64,
    emergency_releases_count: u64,
    last_target_hwnd: Option<u64>,
    active_lease_generation: u64,
    revoked_lease_generation: u64,
}

/// Fail-safe, state-tracking input actuator enforcing ownership leases and zero stuck inputs.
pub struct FailSafeInputActuator {
    backend: Arc<dyn RawInputBackend>,
    config: SafeActuatorConfig,
    state: Mutex<InputTrackerState>,
}

impl FailSafeInputActuator {
    /// Creates a new `FailSafeInputActuator` with a custom OS message backend.
    pub fn new_with_backend(backend: Arc<dyn RawInputBackend>, config: SafeActuatorConfig) -> Self {
        Self {
            backend,
            config,
            state: Mutex::new(InputTrackerState::default()),
        }
    }

    /// Creates a native Windows input actuator using Win32 `PostMessageW`.
    #[cfg(windows)]
    pub fn new_native(config: SafeActuatorConfig) -> Self {
        Self::new_with_backend(Arc::new(WindowsRawBackend), config)
    }

    /// Creates an offline mock actuator paired with an inspectable event recorder.
    pub fn new_mock(config: SafeActuatorConfig) -> (Self, Arc<MockRawBackend>) {
        let mock = Arc::new(MockRawBackend::new());
        let actuator = Self::new_with_backend(mock.clone(), config);
        (actuator, mock)
    }

    pub fn config(&self) -> &SafeActuatorConfig {
        &self.config
    }

    /// Returns `true` if and only if zero physical keys and zero mouse buttons are held down.
    pub fn is_clean(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.held_keys.is_empty() && state.held_mouse_buttons.is_empty()
    }

    /// Returns the number of currently latched keyboard keys.
    pub fn held_key_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .held_keys
            .len()
    }

    /// Returns the number of currently latched mouse buttons.
    pub fn held_button_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .held_mouse_buttons
            .len()
    }

    /// Returns a snapshot of all currently latched virtual key codes.
    pub fn held_keys(&self) -> Vec<u32> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .held_keys
            .iter()
            .copied()
            .collect()
    }

    /// Returns a snapshot of all currently latched mouse buttons.
    pub fn held_buttons(&self) -> Vec<u8> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .held_mouse_buttons
            .iter()
            .copied()
            .collect()
    }

    /// Returns the last known cursor client position.
    pub fn cursor_pos(&self) -> (i32, i32) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cursor_pos
    }

    /// Returns total successful event dispatches.
    pub fn total_dispatched(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .total_dispatched
    }

    /// Returns total emergency release invocations.
    pub fn total_emergency_releases(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .emergency_releases_count
    }

    /// Activates a monotonically increasing lease generation (`P-38` / `P-39`) on the same
    /// synchronization boundary used by key-down/up dispatch and exact-generation revocation.
    pub fn activate_lease_generation(&self, generation: u64) -> Result<(), PlatformError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if generation == 0
            || generation <= state.active_lease_generation
            || generation <= state.revoked_lease_generation
        {
            return Err(PlatformError::AccessDenied(format!(
                "lease generation {generation} must strictly advance past active={} revoked={}",
                state.active_lease_generation, state.revoked_lease_generation
            )));
        }
        state.active_lease_generation = generation;
        Ok(())
    }

    /// Returns the currently active lease generation (`0` when unversioned).
    pub fn active_lease_generation(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_lease_generation
    }

    /// Returns the highest revoked lease generation (`0` when none).
    pub fn revoked_lease_generation(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revoked_lease_generation
    }

    /// Atomically revokes `generation` if and only if it matches `active_lease_generation`,
    /// releasing and acknowledging all held keys and mouse buttons under the same mutex boundary
    /// as `KeyDown`/`MouseDown` (`P-38` / `P-39`).
    ///
    /// - Delayed revokes for prior/inactive generations fail closed with `AccessDenied` without
    ///   touching a newer generation's held inputs.
    /// - Failed OS Up deliveries remain tracked in `held_keys` / `held_mouse_buttons` and return
    ///   `ActuationFailed` so callers never hand off an OS lease while a key stays stuck down.
    pub fn revoke_lease_generation(
        &self,
        hwnd: u64,
        generation: u64,
    ) -> Result<usize, PlatformError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if generation == 0 || state.active_lease_generation != generation {
            return Err(PlatformError::AccessDenied(format!(
                "stale or inactive lease generation {generation} (active={})",
                state.active_lease_generation
            )));
        }
        state.revoked_lease_generation = generation;
        let target_hwnd = if hwnd != 0 {
            hwnd
        } else {
            state.last_target_hwnd.unwrap_or(0)
        };
        self.release_held_locked(&mut state, target_hwnd)
    }

    fn release_held_locked(
        &self,
        state: &mut InputTrackerState,
        hwnd: u64,
    ) -> Result<usize, PlatformError> {
        let mut released_count = 0;
        let cursor = state.cursor_pos;

        // 1. Release all held keyboard keys
        let keys: Vec<u32> = state.held_keys.drain().collect();
        for key in keys {
            if self.backend.post_key_up(hwnd, key).is_ok() {
                released_count += 1;
            } else {
                state.held_keys.insert(key);
            }
        }

        // 2. Release all held mouse buttons
        let buttons: Vec<u8> = state.held_mouse_buttons.drain().collect();
        for button in buttons {
            if self
                .backend
                .post_mouse_up(hwnd, button, cursor.0, cursor.1)
                .is_ok()
            {
                released_count += 1;
            } else {
                state.held_mouse_buttons.insert(button);
            }
        }

        state.emergency_releases_count += 1;
        if state.held_keys.is_empty() && state.held_mouse_buttons.is_empty() {
            Ok(released_count)
        } else {
            Err(PlatformError::ActuationFailed(format!(
                "release failed; still held: keys {:?}, buttons {:?}",
                state.held_keys, state.held_mouse_buttons
            )))
        }
    }

    /// Verifies that no keys or mouse buttons remain held; returns an error if unclean.
    pub fn verify_cleanup(&self) -> Result<(), PlatformError> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.held_keys.is_empty() && state.held_mouse_buttons.is_empty() {
            Ok(())
        } else {
            Err(PlatformError::ActuationFailed(format!(
                "Dangling held inputs detected: {} keys ({:?}), {} buttons ({:?})",
                state.held_keys.len(),
                state.held_keys,
                state.held_mouse_buttons.len(),
                state.held_mouse_buttons,
            )))
        }
    }

    /// Verifies both internal actuator latch cleanup and live OS key state (`GetAsyncKeyState`).
    pub fn verify_os_cleanup(&self, vks_to_check: &[u32]) -> Result<(), PlatformError> {
        self.verify_cleanup()?;
        #[cfg(windows)]
        {
            let mut still_held = Vec::new();
            for &vk in vks_to_check {
                if SendInputScanCodeBackend::is_vk_held_os(vk as i32) {
                    still_held.push(vk);
                }
            }
            if !still_held.is_empty() {
                return Err(PlatformError::ActuationFailed(format!(
                    "OS GetAsyncKeyState reports keys still held: {:?}",
                    still_held
                )));
            }
        }
        #[cfg(not(windows))]
        let _ = vks_to_check;
        Ok(())
    }

    /// Releases all currently tracked keys and mouse buttons by emitting explicit Up messages.
    ///
    /// Every held input gets one Up attempt. An input whose Up message failed stays in the held
    /// set, so `is_clean()` and `verify_cleanup()` keep reporting it, and the call returns `Err`.
    /// Dropping failed releases would let a key stay held in the OS while every cleanup check
    /// passed. Returns the number released on success.
    pub fn release_all_held(&self, hwnd: u64) -> Result<usize, PlatformError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.release_held_locked(&mut state, hwnd)
    }

    /// Waits up to `wait_for_focus_ms` for `hwnd` to hold OS foreground focus, then runs a
    /// `countdown_ms` pre-dispatch countdown while continuously verifying focus and `should_abort`.
    ///
    /// Uses caller-injected `clock_ms` (constructor-injected monotonic clock in production,
    /// deterministic counter in tests) and routes sleep through [`Self::sleep_step_ms`] so the
    /// actuator introduces zero new ambient clock/thread calls.
    pub fn wait_for_foreground_and_countdown(
        &self,
        hwnd: u64,
        wait_for_focus_ms: u64,
        countdown_ms: u64,
        clock_ms: impl Fn() -> u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<(), PlatformError> {
        if !self.config.enforce_foreground {
            return Ok(());
        }
        let started_ms = clock_ms();
        let mut countdown_started_ms: Option<u64> = None;

        loop {
            if should_abort() {
                return Err(PlatformError::AccessDenied(
                    "focus-wait/countdown aborted by stop or hard-stop latch".into(),
                ));
            }
            let now = clock_ms();
            if self.backend.is_window_foreground(hwnd) {
                let cd_start = *countdown_started_ms.get_or_insert(now);
                if now.saturating_sub(cd_start) >= countdown_ms {
                    return Ok(());
                }
            } else {
                // Focus lost or not yet acquired: reset countdown and keep waiting up to budget.
                countdown_started_ms = None;
                if now.saturating_sub(started_ms) >= wait_for_focus_ms {
                    return Err(PlatformError::AccessDenied(format!(
                        "Target window 0x{hwnd:X} did not regain OS foreground focus within {wait_for_focus_ms} ms"
                    )));
                }
            }
            // 10 ms: the clock this loop polls also feeds run-card's frame burst
            // (`crate::trial_burst`), which needs at least one poll per 60 Hz frame.
            self.sleep_step_ms(10);
        }
    }

    /// Bounded sleep step honoring `min_sleep_clamp_ms`.
    fn sleep_step_ms(&self, duration_ms: u64) {
        let dur = duration_ms.max(self.config.min_sleep_clamp_ms);
        std::thread::sleep(Duration::from_millis(dur));
    }

    /// Dispatches an input event guarded by an active, unexpired `InputLeaseToken`.
    pub fn dispatch_with_lease(
        &self,
        hwnd: u64,
        event: &InputEvent,
        lease: &InputLeaseToken,
        now_ms: u64,
    ) -> Result<(), PlatformError> {
        if !lease.is_valid(now_ms) {
            if self.config.auto_release_on_error {
                let _ = self.release_all_held(hwnd);
            }
            return Err(PlatformError::AccessDenied(format!(
                "InputLeaseToken #{} owned by '{}' has expired or is invalid at now_ms={}",
                lease.lease_id, lease.owner, now_ms
            )));
        }

        self.dispatch_event(hwnd, event)
    }

    /// Dispatches a relative mouse look delta (`TurnCamera`, `PROP-LOOK-01`) after enforcing
    /// `CursorLockGuard` and `lease`.
    pub fn dispatch_guarded_relative_look(
        &self,
        hwnd: u64,
        dx: i32,
        dy: i32,
        guard: &CursorLockGuard,
        lease: &InputLeaseToken,
        now_ms: u64,
    ) -> Result<(i32, i32), PlatformError> {
        let (cdx, cdy) = guard.validate_delta(dx, dy)?;
        self.dispatch_relative_look(hwnd, cdx, cdy, lease, now_ms)?;
        Ok((cdx, cdy))
    }

    /// Dispatches a relative mouse look delta (`TurnCamera`, `PROP-LOOK-01`) under `lease`
    /// after checking optional foreground focus.
    pub fn dispatch_relative_look(
        &self,
        hwnd: u64,
        dx: i32,
        dy: i32,
        lease: &InputLeaseToken,
        now_ms: u64,
    ) -> Result<(), PlatformError> {
        if !lease.is_valid(now_ms) {
            if self.config.auto_release_on_error {
                let _ = self.release_all_held(hwnd);
            }
            return Err(PlatformError::AccessDenied(
                "InputLeaseToken expired or invalid for relative look".into(),
            ));
        }
        if self.config.enforce_foreground && !self.backend.is_window_foreground(hwnd) {
            if self.config.auto_release_on_error {
                let _ = self.release_all_held(hwnd);
            }
            return Err(PlatformError::AccessDenied(
                "Target window is not foreground for relative look".into(),
            ));
        }
        self.backend.post_relative_mouse_delta(hwnd, dx, dy)
    }

    /// Resolves a `Verified` function binding from `AdapterManifest` and dispatches a bounded
    /// press+release pulse under `lease`. Fails closed on missing/unverified bindings.
    pub fn dispatch_verified_manifest_action(
        &self,
        manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
        action_id: &str,
        hwnd: u64,
        lease: &InputLeaseToken,
        now_ms: u64,
    ) -> Result<(), PlatformError> {
        use maelstrom_core::mimicry::{BindingStatus, BindingTrigger};

        let binding = manifest
            .requires_functions
            .get(action_id)
            .ok_or_else(|| PlatformError::AccessDenied(format!("Missing binding '{action_id}'")))?;
        if binding.status != BindingStatus::Verified {
            return Err(PlatformError::AccessDenied(format!(
                "Binding '{action_id}' is {:?}, not Verified",
                binding.status
            )));
        }
        match binding.trigger {
            BindingTrigger::Key(vk) => {
                self.dispatch_with_lease(
                    hwnd,
                    &InputEvent::KeyDown { key_code: vk },
                    lease,
                    now_ms,
                )?;
                self.dispatch_with_lease(hwnd, &InputEvent::KeyUp { key_code: vk }, lease, now_ms)
            }
            BindingTrigger::MouseButton(btn) => {
                let button = btn.saturating_sub(1);
                self.dispatch_with_lease(hwnd, &InputEvent::MouseDown { button }, lease, now_ms)?;
                self.dispatch_with_lease(hwnd, &InputEvent::MouseUp { button }, lease, now_ms)
            }
        }
    }

    /// Dispatches a `Verified` manifest function binding with a bounded, interruptible key/button
    /// dwell (`hold_ms`), polling foreground focus and `should_abort` (LL takeover / `VK_ESCAPE` /
    /// host stop) every `<= 10 ms` and releasing all held inputs immediately on abort.
    ///
    /// When `hold_ms == 0`, delegates directly to [`Self::dispatch_verified_manifest_action`].
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_verified_manifest_action_with_hold(
        &self,
        manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
        action_id: &str,
        hwnd: u64,
        lease: &InputLeaseToken,
        now_ms: u64,
        hold_ms: u64,
        clock_ms: impl Fn() -> u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<u64, PlatformError> {
        use maelstrom_core::mimicry::{BindingStatus, BindingTrigger};

        if hold_ms == 0 {
            self.dispatch_verified_manifest_action(manifest, action_id, hwnd, lease, now_ms)?;
            return Ok(0);
        }

        let binding = manifest
            .requires_functions
            .get(action_id)
            .ok_or_else(|| PlatformError::AccessDenied(format!("Missing binding '{action_id}'")))?;
        if binding.status != BindingStatus::Verified {
            return Err(PlatformError::AccessDenied(format!(
                "Binding '{action_id}' is {:?}, not Verified",
                binding.status
            )));
        }
        let (down_ev, up_ev) = match binding.trigger {
            BindingTrigger::Key(vk) => (
                InputEvent::KeyDown { key_code: vk },
                InputEvent::KeyUp { key_code: vk },
            ),
            BindingTrigger::MouseButton(btn) => {
                let button = btn.saturating_sub(1);
                (
                    InputEvent::MouseDown { button },
                    InputEvent::MouseUp { button },
                )
            }
        };

        self.dispatch_with_lease(hwnd, &down_ev, lease, now_ms)?;
        self.hold_then_release(hwnd, &up_ev, lease, now_ms, hold_ms, clock_ms, should_abort)
    }

    /// After the down event: waits `hold_ms`, polling every `<= 10 ms`, then sends `up_ev`.
    /// The hold ends early, with everything released, on abort (takeover, hard stop, host stop),
    /// foreground loss, or the lease expiring. The lease is checked at the current time
    /// (`now_ms` plus the time held so far): checking the fixed `now_ms` let a hold outlive its
    /// lease (found in review, 2026-12-09). Returns the time actually held.
    #[allow(clippy::too_many_arguments)]
    fn hold_then_release(
        &self,
        hwnd: u64,
        up_ev: &InputEvent,
        lease: &InputLeaseToken,
        now_ms: u64,
        hold_ms: u64,
        clock_ms: impl Fn() -> u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<u64, PlatformError> {
        self.hold_then_release_looking(
            hwnd,
            up_ev,
            lease,
            now_ms,
            hold_ms,
            None,
            clock_ms,
            should_abort,
        )
        .map(|(held, _)| held)
    }

    /// [`Self::hold_then_release`] that also turns the camera while the key is down, by
    /// [`Self::run_look_schedule`]: walking and turning together under the one input owner.
    /// Returns `(time held, look steps sent)`.
    #[allow(clippy::too_many_arguments)]
    fn hold_then_release_looking(
        &self,
        hwnd: u64,
        up_ev: &InputEvent,
        lease: &InputLeaseToken,
        now_ms: u64,
        hold_ms: u64,
        look: Option<&LookSchedule>,
        clock_ms: impl Fn() -> u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<(u64, u32), PlatformError> {
        let (held, looks) = self.run_look_schedule(
            hwnd,
            lease,
            now_ms,
            hold_ms,
            look,
            &[],
            clock_ms,
            should_abort,
        )?;
        // The release itself is sent under the hold's start time so an expiring lease never
        // blocks letting go; if it still fails, everything held is released.
        if let Err(err) = self.dispatch_with_lease(hwnd, up_ev, lease, now_ms) {
            let _ = self.release_all_held(hwnd);
            return Err(err);
        }
        Ok((held, looks))
    }

    /// Runs for `duration_ms`, polling every `<= 8 ms`, sending each due step of `look` (if
    /// any) through [`Self::dispatch_guarded_relative_look`]. Steps that fall due together
    /// (a slow poll) go out as one summed delta, so no counts are lost or bunched later.
    /// Ends early, releasing everything held, on abort (takeover, hard stop, host stop),
    /// foreground loss, lease expiry (checked at `now_ms` plus elapsed time) or a refused
    /// look. Returns `(time elapsed, look deltas sent)`.
    #[allow(clippy::too_many_arguments)]
    fn run_look_schedule(
        &self,
        hwnd: u64,
        lease: &InputLeaseToken,
        now_ms: u64,
        duration_ms: u64,
        look: Option<&LookSchedule>,
        taps: &[KeyTap],
        clock_ms: impl Fn() -> u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<(u64, u32), PlatformError> {
        let start = clock_ms();
        let guard = look.map(|l| CursorLockGuard {
            pointer_locked: true,
            foreground_verified: true,
            max_step_px: l.max_step_px,
        });
        let (mut next, mut sent) = (0usize, 0u32);
        let mut tap_state = vec![0u8; taps.len()];
        loop {
            let held = clock_ms().saturating_sub(start);
            if should_abort()
                || !lease.is_valid(now_ms.saturating_add(held))
                || (self.config.enforce_foreground && !self.backend.is_window_foreground(hwnd))
            {
                let _ = self.release_all_held(hwnd);
                return Err(PlatformError::AccessDenied(
                    "Hold dwell interrupted by takeover, hard-stop, foreground focus loss or \
                     lease expiry"
                        .into(),
                ));
            }
            if let (Some(l), Some(g)) = (look, guard.as_ref()) {
                let (mut dx, mut dy) = (0i32, 0i32);
                while let Some(step) = l.steps.get(next).filter(|s| s.at_ms <= held) {
                    dx += step.dx;
                    dy += step.dy;
                    next += 1;
                }
                if dx != 0 || dy != 0 {
                    if let Err(err) = self.dispatch_guarded_relative_look(
                        hwnd,
                        dx,
                        dy,
                        g,
                        lease,
                        now_ms.saturating_add(held),
                    ) {
                        let _ = self.release_all_held(hwnd);
                        return Err(err);
                    }
                    sent += 1;
                }
            }
            // Timed taps: down at `at_ms`, up at `up_ms` (0 = not yet, 1 = down, 2 = done).
            for (t, st) in taps.iter().zip(tap_state.iter_mut()) {
                let ev = match *st {
                    0 if held >= t.at_ms => Some(InputEvent::KeyDown { key_code: t.vk }),
                    1 if held >= t.up_ms => Some(InputEvent::KeyUp { key_code: t.vk }),
                    _ => None,
                };
                if let Some(ev) = ev {
                    if let Err(err) =
                        self.dispatch_with_lease(hwnd, &ev, lease, now_ms.saturating_add(held))
                    {
                        let _ = self.release_all_held(hwnd);
                        return Err(err);
                    }
                    *st += 1;
                }
            }
            if held >= duration_ms {
                break;
            }
            self.sleep_step_ms(duration_ms.saturating_sub(held).min(8));
        }
        // A tap still down when the time runs out is let go now.
        for (t, st) in taps.iter().zip(&tap_state) {
            if *st == 1 {
                if let Err(err) = self.dispatch_with_lease(
                    hwnd,
                    &InputEvent::KeyUp { key_code: t.vk },
                    lease,
                    now_ms,
                ) {
                    let _ = self.release_all_held(hwnd);
                    return Err(err);
                }
            }
        }
        Ok((clock_ms().saturating_sub(start).max(duration_ms), sent))
    }

    /// Turns the camera along `look` with no key held (a smooth `TurnCamera`): same guards
    /// and release as a hold. Returns `(time taken, look deltas sent)`.
    pub fn dispatch_look_schedule(
        &self,
        hwnd: u64,
        look: &LookSchedule,
        lease: &InputLeaseToken,
        now_ms: u64,
        clock_ms: impl Fn() -> u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<(u64, u32), PlatformError> {
        self.run_look_schedule(
            hwnd,
            lease,
            now_ms,
            look.end_ms(),
            Some(look),
            &[],
            clock_ms,
            should_abort,
        )
    }

    /// Dispatches a manifest binding gated by [`maelstrom_core::onboard_packet::OnboardPermissionMode::may_dispatch`]
    /// (`Calibrate` permits `Provisional | Candidate | Verified`; `Play` permits only `Verified`;
    /// `Observe` permits nothing) with interruptible `hold_ms` dwell.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_manifest_action_for_mode_with_hold(
        &self,
        manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
        action_id: &str,
        mode: maelstrom_core::onboard_packet::OnboardPermissionMode,
        hwnd: u64,
        lease: &InputLeaseToken,
        now_ms: u64,
        hold_ms: u64,
        clock_ms: impl Fn() -> u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<u64, PlatformError> {
        use maelstrom_core::mimicry::BindingTrigger;

        let binding = manifest
            .requires_functions
            .get(action_id)
            .ok_or_else(|| PlatformError::AccessDenied(format!("Missing binding '{action_id}'")))?;
        if !mode.may_dispatch(binding.status) {
            return Err(PlatformError::AccessDenied(format!(
                "Binding '{action_id}' ({:?}) not permitted under {:?}",
                binding.status, mode
            )));
        }
        let (down_ev, up_ev) = match binding.trigger {
            BindingTrigger::Key(vk) => (
                InputEvent::KeyDown { key_code: vk },
                InputEvent::KeyUp { key_code: vk },
            ),
            BindingTrigger::MouseButton(btn) => {
                let button = btn.saturating_sub(1);
                (
                    InputEvent::MouseDown { button },
                    InputEvent::MouseUp { button },
                )
            }
        };

        self.dispatch_with_lease(hwnd, &down_ev, lease, now_ms)?;
        if hold_ms == 0 {
            self.dispatch_with_lease(hwnd, &up_ev, lease, now_ms)?;
            return Ok(0);
        }
        self.hold_then_release(hwnd, &up_ev, lease, now_ms, hold_ms, clock_ms, should_abort)
    }

    /// [`Self::dispatch_manifest_action_for_mode_with_hold`] for a key binding, turning the
    /// camera by `look` while the key is down and pressing `chord` keys with it: a part with
    /// no `hold_ms` is held for the whole hold (Sprint with MoveForward), one with `hold_ms`
    /// is tapped at `at_ms` (Jump mid-walk). Every key is resolved and mode-gated like the
    /// main one (`Calibrate` may press Candidates; `Play` only Verified bindings), and abort,
    /// foreground loss or lease expiry release all of them. Returns `(time held, look steps)`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_manifest_action_for_mode_with_hold_and_look(
        &self,
        manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
        action_id: &str,
        mode: maelstrom_core::onboard_packet::OnboardPermissionMode,
        hwnd: u64,
        lease: &InputLeaseToken,
        now_ms: u64,
        hold_ms: u64,
        look: Option<&LookSchedule>,
        chord: &[ChordPart],
        clock_ms: impl Fn() -> u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<(u64, u32), PlatformError> {
        use maelstrom_core::mimicry::BindingTrigger;

        let key_of = |id: &str| -> Result<u32, PlatformError> {
            let binding = manifest
                .requires_functions
                .get(id)
                .ok_or_else(|| PlatformError::AccessDenied(format!("Missing binding '{id}'")))?;
            if !mode.may_dispatch(binding.status) {
                return Err(PlatformError::AccessDenied(format!(
                    "Binding '{id}' ({:?}) not permitted under {:?}",
                    binding.status, mode
                )));
            }
            match binding.trigger {
                BindingTrigger::Key(vk) => Ok(vk),
                BindingTrigger::MouseButton(_) => Err(PlatformError::AccessDenied(format!(
                    "a held chord needs key bindings; '{id}' is a mouse button"
                ))),
            }
        };
        // Resolve everything before the first key goes down: a bad part sends nothing.
        let vk = key_of(action_id)?;
        let mut held_extra = Vec::new();
        let mut taps = Vec::new();
        for part in chord {
            let k = key_of(&part.action_id)?;
            match part.hold_ms {
                None => held_extra.push(k),
                Some(h) => taps.push(KeyTap {
                    vk: k,
                    at_ms: part.at_ms,
                    up_ms: part.at_ms + h.max(1),
                }),
            }
        }
        self.dispatch_with_lease(hwnd, &InputEvent::KeyDown { key_code: vk }, lease, now_ms)?;
        for k in &held_extra {
            if let Err(err) =
                self.dispatch_with_lease(hwnd, &InputEvent::KeyDown { key_code: *k }, lease, now_ms)
            {
                let _ = self.release_all_held(hwnd);
                return Err(err);
            }
        }
        let res = self
            .run_look_schedule(
                hwnd,
                lease,
                now_ms,
                hold_ms.max(1),
                look,
                &taps,
                clock_ms,
                should_abort,
            )
            .and_then(|(held, looks)| {
                // Released under the hold's start time, as in `hold_then_release`.
                for k in std::iter::once(vk).chain(held_extra.iter().copied()) {
                    self.dispatch_with_lease(
                        hwnd,
                        &InputEvent::KeyUp { key_code: k },
                        lease,
                        now_ms,
                    )?;
                }
                Ok((held, looks))
            });
        if res.is_err() {
            let _ = self.release_all_held(hwnd);
        }
        res
    }

    /// Dispatches a `KeyUp`-first sequence of [`maelstrom_core::wasd_modulator::KeyChordEdge`]s
    /// produced by [`maelstrom_core::wasd_modulator::WasdSigmaDeltaModulator`], releasing all held
    /// inputs immediately if any edge fails or `lease` expires (`PROP-WASD-SIGMADELTA-01`).
    pub fn dispatch_wasd_chord_edges_with_lease(
        &self,
        hwnd: u64,
        edges: &[maelstrom_core::wasd_modulator::KeyChordEdge],
        lease: &InputLeaseToken,
        now_ms: u64,
    ) -> Result<usize, PlatformError> {
        let mut sent = 0usize;
        for edge in edges {
            let ev = if edge.is_down {
                InputEvent::KeyDown {
                    key_code: u32::from(edge.vk),
                }
            } else {
                InputEvent::KeyUp {
                    key_code: u32::from(edge.vk),
                }
            };
            if let Err(err) = self.dispatch_with_lease(hwnd, &ev, lease, now_ms) {
                let _ = self.release_all_held(hwnd);
                return Err(err);
            }
            sent += 1;
        }
        Ok(sent)
    }

    /// Dispatches a lease-guarded long-hover client click (`MouseMove` -> 3 subtle relative hover
    /// motion wiggles `[(2, 0), (-2, 1), (0, -1)]` [`HOVER_WIGGLE_GAP_MS`] apart -> settle
    /// [`HOVER_SETTLE_MS`] -> `MouseDown` -> [`HOVER_CLICK_HOLD_MS`] -> `MouseUp`), ported into
    /// the single authoritative actuator from `MC-MENU-HOP-20261207` for game menus (such as
    /// Minecraft Bedrock) that update hover focus only on motion events. The timings are the ones
    /// that run qualified; shorter ones only highlighted the button in that run. The abort check
    /// and the lease are re-checked right before the button goes down.
    pub fn dispatch_long_hover_client_click(
        &self,
        hwnd: u64,
        client_x: i32,
        client_y: i32,
        lease: &InputLeaseToken,
        now_ms: u64,
        should_abort: impl Fn() -> bool,
    ) -> Result<(), PlatformError> {
        self.dispatch_with_lease(
            hwnd,
            &InputEvent::MouseMove {
                x: client_x,
                y: client_y,
            },
            lease,
            now_ms,
        )?;
        for (dx, dy) in [(2, 0), (-2, 1), (0, -1)] {
            if should_abort() {
                let _ = self.release_all_held(hwnd);
                return Err(PlatformError::AccessDenied(
                    "long-hover click aborted before button down".into(),
                ));
            }
            self.sleep_step_ms(HOVER_WIGGLE_GAP_MS);
            self.dispatch_relative_look(hwnd, dx, dy, lease, now_ms)?;
        }
        self.sleep_step_ms(HOVER_SETTLE_MS);
        let waited = 3 * HOVER_WIGGLE_GAP_MS + HOVER_SETTLE_MS;
        if should_abort() || !lease.is_valid(now_ms.saturating_add(waited)) {
            return Err(PlatformError::AccessDenied(
                "long-hover click aborted or lease expired before button down".into(),
            ));
        }
        self.dispatch_with_lease(hwnd, &InputEvent::MouseDown { button: 0 }, lease, now_ms)?;
        self.sleep_step_ms(HOVER_CLICK_HOLD_MS);
        if let Err(err) =
            self.dispatch_with_lease(hwnd, &InputEvent::MouseUp { button: 0 }, lease, now_ms)
        {
            let _ = self.release_all_held(hwnd);
            return Err(err);
        }
        Ok(())
    }

    /// Dispatches a batch of events sequentially.
    ///
    /// Halts and executes `release_all_held` immediately upon the first failure.
    pub fn dispatch_batch(&self, hwnd: u64, events: &[InputEvent]) -> Result<usize, PlatformError> {
        let mut dispatched = 0;
        for event in events {
            match self.dispatch_event(hwnd, event) {
                Ok(_) => dispatched += 1,
                Err(err) => {
                    if self.config.auto_release_on_error {
                        let _ = self.release_all_held(hwnd);
                    }
                    return Err(err);
                }
            }
        }
        Ok(dispatched)
    }

    /// Dispatches a batch of events guarded by an active input lease.
    pub fn dispatch_batch_with_lease(
        &self,
        hwnd: u64,
        events: &[InputEvent],
        lease: &InputLeaseToken,
        now_ms: u64,
    ) -> Result<usize, PlatformError> {
        if !lease.is_valid(now_ms) {
            if self.config.auto_release_on_error {
                let _ = self.release_all_held(hwnd);
            }
            return Err(PlatformError::AccessDenied(format!(
                "InputLeaseToken #{} expired at now_ms={}",
                lease.lease_id, now_ms
            )));
        }

        self.dispatch_batch(hwnd, events)
    }
}

impl InputActuator for FailSafeInputActuator {
    fn dispatch_event(&self, hwnd: u64, event: &InputEvent) -> Result<(), PlatformError> {
        // 1. Foreground window focus enforcement
        if self.config.enforce_foreground && !self.backend.is_window_foreground(hwnd) {
            if self.config.auto_release_on_error {
                let _ = self.release_all_held(hwnd);
            }
            return Err(PlatformError::AccessDenied(format!(
                "Target window 0x{:X} does not hold OS foreground focus",
                hwnd
            )));
        }

        // 2. Dispatch event with latch tracking ordered on the same mutex boundary as
        //    `revoke_lease_generation` (`P-38` / `P-39`):
        //    - When revoke wins the lock, `KeyDown`/`MouseDown` exits with `AccessDenied` and zero
        //      OS down events.
        //    - When `KeyDown` wins the lock, `post_key_down` + `held_keys.insert` both finish
        //      before `revoke_lease_generation` acquires the lock, guaranteeing one acknowledged
        //      `KeyUp` and refusing duplicate post-revocation `KeyUp` calls.
        let generation_revoked = |s: &InputTrackerState| {
            s.active_lease_generation != 0
                && s.revoked_lease_generation >= s.active_lease_generation
        };
        // A key the backend can never send is refused before it is tracked as held; otherwise
        // its release could never succeed and the lease could never be released.
        if let InputEvent::KeyDown { key_code } | InputEvent::KeyPress { key_code } = event {
            if !self.backend.can_send_key(*key_code) {
                return Err(PlatformError::ActuationFailed(format!(
                    "No scan code mapping for virtual key 0x{key_code:X}; nothing sent"
                )));
            }
        }
        let result = match event {
            InputEvent::KeyDown { key_code } => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if generation_revoked(&state) {
                    return Err(PlatformError::AccessDenied(
                        "active lease generation has been revoked".into(),
                    ));
                }
                state.last_target_hwnd = Some(hwnd);
                state.held_keys.insert(*key_code);
                self.backend.post_key_down(hwnd, *key_code)
            }
            InputEvent::KeyUp { key_code } => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if generation_revoked(&state) && !state.held_keys.contains(key_code) {
                    return Err(PlatformError::AccessDenied(
                        "active lease generation revoked; key already released".into(),
                    ));
                }
                state.last_target_hwnd = Some(hwnd);
                self.backend.post_key_up(hwnd, *key_code)?;
                state.held_keys.remove(key_code);
                Ok(())
            }
            InputEvent::KeyPress { key_code } => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if generation_revoked(&state) {
                    return Err(PlatformError::AccessDenied(
                        "active lease generation has been revoked".into(),
                    ));
                }
                state.last_target_hwnd = Some(hwnd);
                state.held_keys.insert(*key_code);
                let down = self.backend.post_key_down(hwnd, *key_code);
                let up = self.backend.post_key_up(hwnd, *key_code);
                if up.is_ok() {
                    state.held_keys.remove(key_code);
                }
                down.and(up)
            }
            InputEvent::MouseDown { button } => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if generation_revoked(&state) {
                    return Err(PlatformError::AccessDenied(
                        "active lease generation has been revoked".into(),
                    ));
                }
                state.last_target_hwnd = Some(hwnd);
                state.held_mouse_buttons.insert(*button);
                let (cx, cy) = state.cursor_pos;
                self.backend.post_mouse_down(hwnd, *button, cx, cy)
            }
            InputEvent::MouseUp { button } => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if generation_revoked(&state) && !state.held_mouse_buttons.contains(button) {
                    return Err(PlatformError::AccessDenied(
                        "active lease generation revoked; mouse button already released".into(),
                    ));
                }
                state.last_target_hwnd = Some(hwnd);
                let (cx, cy) = state.cursor_pos;
                let res = self.backend.post_mouse_up(hwnd, *button, cx, cy);
                if res.is_ok() {
                    state.held_mouse_buttons.remove(button);
                }
                res
            }
            InputEvent::MouseClick { x, y, button } => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if generation_revoked(&state) {
                    return Err(PlatformError::AccessDenied(
                        "active lease generation has been revoked".into(),
                    ));
                }
                state.last_target_hwnd = Some(hwnd);
                state.cursor_pos = (*x, *y);
                state.held_mouse_buttons.insert(*button);

                let _ = self.backend.post_mouse_move(hwnd, *x, *y);
                let res_down = self.backend.post_mouse_down(hwnd, *button, *x, *y);
                let res_up = self.backend.post_mouse_up(hwnd, *button, *x, *y);
                if res_up.is_ok() {
                    state.held_mouse_buttons.remove(button);
                }
                res_down.and(res_up)
            }
            InputEvent::MouseMove { x, y } => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if generation_revoked(&state) {
                    return Err(PlatformError::AccessDenied(
                        "active lease generation has been revoked".into(),
                    ));
                }
                state.last_target_hwnd = Some(hwnd);
                state.cursor_pos = (*x, *y);
                self.backend.post_mouse_move(hwnd, *x, *y)
            }
            InputEvent::Sleep { duration_ms } => {
                self.sleep_step_ms(*duration_ms);
                Ok(())
            }
        };

        if let Err(ref e) = result {
            if self.config.auto_release_on_error {
                let _ = self.release_all_held(hwnd);
            }
            return Err(PlatformError::ActuationFailed(format!(
                "Dispatch failed: {e}"
            )));
        }

        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .total_dispatched += 1;
        Ok(())
    }

    fn release_all_keys(&self) -> Result<(), PlatformError> {
        let hwnd = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_target_hwnd
            .unwrap_or(0);
        self.release_all_held(hwnd).map(|_| ())
    }
}

impl Drop for FailSafeInputActuator {
    fn drop(&mut self) {
        if !self.is_clean() {
            let hwnd = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .last_target_hwnd
                .unwrap_or(0);
            let _ = self.release_all_held(hwnd);
        }
    }
}

/// A closed camera path for [`LookSchedule::shape`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookShape {
    Circle,
    FigureEight,
}

/// A key pressed with a held action ([`FailSafeInputActuator::dispatch_manifest_action_for_mode_with_hold_and_look`]),
/// named by its manifest action: held for the whole hold when `hold_ms` is `None` (Sprint with
/// MoveForward), else tapped for `hold_ms` starting `at_ms` into the hold (Jump mid-walk).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChordPart {
    pub action_id: String,
    pub at_ms: u64,
    pub hold_ms: Option<u64>,
}

/// A resolved timed tap: key `vk` down at `at_ms`, up at `up_ms` into the hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyTap {
    pub vk: u32,
    pub at_ms: u64,
    pub up_ms: u64,
}

/// One planned mouse delta of a [`LookSchedule`], due `at_ms` after the schedule starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookStep {
    pub at_ms: u64,
    pub dx: i32,
    pub dy: i32,
}

/// A planned camera move: mouse deltas on a timeline, each clamped to `max_step_px` by
/// [`CursorLockGuard`]. Run alone ([`FailSafeInputActuator::dispatch_look_schedule`]) or while
/// a key is held (walking or strafing while turning). [`Self::eased`] is the human-like one:
/// one big delta snaps the view, and a constant rate starts and stops abruptly (owner,
/// 2026-12-09: "a bit less snappy").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookSchedule {
    pub steps: Vec<LookStep>,
    pub max_step_px: i32,
}

impl LookSchedule {
    /// `(dx, dy)` every `every_ms` for `duration_ms`, starting at 0: a constant turn rate.
    pub fn constant(dx: i32, dy: i32, every_ms: u64, duration_ms: u64, max_step_px: i32) -> Self {
        let every = every_ms.max(1);
        let steps = (0..duration_ms.div_ceil(every))
            .map(|i| LookStep {
                at_ms: i * every,
                dx,
                dy,
            })
            .collect();
        Self { steps, max_step_px }
    }

    /// Turns exactly `(total_dx, total_dy)` over `duration_ms`, one delta per `step_ms`, with
    /// the turn rate rising from zero over `ramp_ms`, cruising, and falling back to zero over
    /// the last `ramp_ms` (raised-cosine ramps: the rate and its slope are continuous, so the
    /// view eases in and out). `ramp_ms` is capped at half the duration, where the whole move
    /// is one smooth bell. Rounding is carried forward, so the steps sum to the totals.
    pub fn eased(
        total_dx: i32,
        total_dy: i32,
        duration_ms: u64,
        ramp_ms: u64,
        step_ms: u64,
        max_step_px: i32,
    ) -> Self {
        let (tx, ty) = (f64::from(total_dx), f64::from(total_dy));
        Self::traced(duration_ms, ramp_ms, step_ms, max_step_px, |s| {
            (tx * s, ty * s)
        })
    }

    /// Traces a closed `shape` of `radius` counts once over `duration_ms`, eased in and out
    /// like [`Self::eased`], starting and ending where it began (so a return-to-start grader
    /// can check it). Mouse +x turns right and +y looks down. Mind the pitch limit: a circle
    /// spans `2 * radius` vertically from its start, a figure of eight `radius / 2` each way;
    /// past straight up or down the game clamps the view and the path no longer closes (a
    /// radius-400 circle from level, about 104 degrees down, ended 271 px off: 2026-12-09).
    pub fn shape(
        shape: LookShape,
        radius: f64,
        duration_ms: u64,
        ramp_ms: u64,
        step_ms: u64,
        max_step_px: i32,
    ) -> Self {
        let tau = std::f64::consts::TAU;
        Self::traced(duration_ms, ramp_ms, step_ms, max_step_px, |s| {
            let th = tau * s;
            match shape {
                // Rightwards along the top first, then down and round.
                LookShape::Circle => (radius * th.sin(), radius * (1.0 - th.cos())),
                // Lissajous 1:2, crossing itself at the start point.
                LookShape::FigureEight => (radius * th.sin(), radius * th.sin() * th.cos()),
            }
        })
    }

    /// Samples `curve(progress)` (progress 0 to 1, eased by raised-cosine ramps) once per
    /// `step_ms` and emits the integer differences, rounding carried forward so the steps sum
    /// to `curve(1) - curve(0)`.
    fn traced(
        duration_ms: u64,
        ramp_ms: u64,
        step_ms: u64,
        max_step_px: i32,
        curve: impl Fn(f64) -> (f64, f64),
    ) -> Self {
        let step = step_ms.max(1);
        let n = duration_ms.div_ceil(step).max(1);
        let dur = (n * step) as f64;
        let ramp = (ramp_ms as f64).clamp(0.0, dur / 2.0);
        let rate = |t: f64| {
            let edge = t.min(dur - t);
            if ramp <= 0.0 || edge >= ramp {
                1.0
            } else {
                (std::f64::consts::FRAC_PI_2 * edge / ramp).sin().powi(2)
            }
        };
        let weights: Vec<f64> = (0..n)
            .map(|i| rate((i as f64 + 0.5) * step as f64))
            .collect();
        let total: f64 = weights.iter().sum();
        let (x0, y0) = curve(0.0);
        let (mut cum, mut prev_x, mut prev_y) = (0.0f64, 0i32, 0i32);
        let mut steps = Vec::with_capacity(n as usize);
        for (i, w) in weights.iter().enumerate() {
            cum += w / total;
            // The last sample is exactly the curve's end (floating sums can stop short of 1).
            let s = if i + 1 == weights.len() { 1.0 } else { cum };
            let (cx, cy) = curve(s);
            let x = (cx - x0).round() as i32;
            let y = (cy - y0).round() as i32;
            if x != prev_x || y != prev_y {
                steps.push(LookStep {
                    at_ms: i as u64 * step,
                    dx: x - prev_x,
                    dy: y - prev_y,
                });
            }
            (prev_x, prev_y) = (x, y);
        }
        Self { steps, max_step_px }
    }

    /// When the last step is due.
    pub fn end_ms(&self) -> u64 {
        self.steps.last().map_or(0, |s| s.at_ms)
    }

    /// The summed deltas.
    pub fn total(&self) -> (i32, i32) {
        self.steps
            .iter()
            .fold((0, 0), |(x, y), s| (x + s.dx, y + s.dy))
    }
}

/// Deterministic cursor-lock guard (`PROP-LOOK-01`) preventing camera spin on absolute-cursor
/// fallback by requiring verified pointer-lock, foreground focus, and bounded per-step deltas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorLockGuard {
    pub pointer_locked: bool,
    pub foreground_verified: bool,
    pub max_step_px: i32,
}

impl CursorLockGuard {
    pub fn validate_delta(&self, dx: i32, dy: i32) -> Result<(i32, i32), PlatformError> {
        if !self.pointer_locked {
            return Err(PlatformError::AccessDenied(
                "CursorLockGuard rejected relative look: pointer_locked=false".into(),
            ));
        }
        if !self.foreground_verified {
            return Err(PlatformError::AccessDenied(
                "CursorLockGuard rejected relative look: foreground_verified=false".into(),
            ));
        }
        if self.max_step_px <= 0 {
            return Err(PlatformError::AccessDenied(
                "CursorLockGuard rejected relative look: max_step_px <= 0".into(),
            ));
        }
        Ok((
            dx.clamp(-self.max_step_px, self.max_step_px),
            dy.clamp(-self.max_step_px, self.max_step_px),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_w_release_is_retained_for_cleanup_retry() {
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig::default());
        actuator
            .dispatch_event(42, &InputEvent::KeyDown { key_code: 87 })
            .unwrap();
        mock.set_fail_next(true);
        assert!(actuator
            .dispatch_event(42, &InputEvent::KeyUp { key_code: 87 })
            .is_err());
        assert_eq!(actuator.held_keys(), vec![87]);
        assert!(actuator.verify_cleanup().is_err());
        mock.set_fail_next(false);
        assert_eq!(actuator.release_all_held(42).unwrap(), 1);
        assert!(actuator.verify_cleanup().is_ok());
    }

    #[test]
    fn test_key_latch_tracking_and_normal_release() {
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig::default());
        assert!(actuator.is_clean());
        assert_eq!(actuator.held_key_count(), 0);

        // Press 'W' (VK 0x57)
        actuator
            .dispatch_event(0x1001, &InputEvent::KeyDown { key_code: 0x57 })
            .expect("KeyDown W failed");
        assert!(!actuator.is_clean());
        assert_eq!(actuator.held_key_count(), 1);
        assert_eq!(actuator.held_keys(), vec![0x57]);
        assert!(actuator.verify_cleanup().is_err());

        // Release 'W'
        actuator
            .dispatch_event(0x1001, &InputEvent::KeyUp { key_code: 0x57 })
            .expect("KeyUp W failed");
        assert!(actuator.is_clean());
        assert_eq!(actuator.held_key_count(), 0);
        assert!(actuator.verify_cleanup().is_ok());

        let events = mock.recorded_events();
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            MockRawEvent::KeyDown {
                hwnd: 0x1001,
                key_code: 0x57
            }
        );
        assert_eq!(
            events[1],
            MockRawEvent::KeyUp {
                hwnd: 0x1001,
                key_code: 0x57
            }
        );
    }

    #[test]
    fn test_mouse_button_latch_and_cursor_tracking() {
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig::default());

        actuator
            .dispatch_event(0x1001, &InputEvent::MouseMove { x: 400, y: 300 })
            .expect("MouseMove failed");
        assert_eq!(actuator.cursor_pos(), (400, 300));

        // Press left mouse button
        actuator
            .dispatch_event(0x1001, &InputEvent::MouseDown { button: 0 })
            .expect("MouseDown failed");
        assert_eq!(actuator.held_button_count(), 1);
        assert_eq!(actuator.held_buttons(), vec![0]);

        // Release left mouse button
        actuator
            .dispatch_event(0x1001, &InputEvent::MouseUp { button: 0 })
            .expect("MouseUp failed");
        assert!(actuator.is_clean());

        let events = mock.recorded_events();
        assert_eq!(events.len(), 3);
        assert_eq!(
            events[1],
            MockRawEvent::MouseDown {
                hwnd: 0x1001,
                button: 0,
                x: 400,
                y: 300
            }
        );
        assert_eq!(
            events[2],
            MockRawEvent::MouseUp {
                hwnd: 0x1001,
                button: 0,
                x: 400,
                y: 300
            }
        );
    }

    /// A rejected Up message must not be dropped from the latch set: the input may still be held
    /// in the OS, so cleanup checks have to keep failing until a release succeeds.
    #[test]
    fn failed_release_stays_latched_and_fails_cleanup() {
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig::default());
        actuator
            .dispatch_event(0x2002, &InputEvent::KeyDown { key_code: 0x57 })
            .unwrap();
        mock.set_fail_next(true);
        assert!(actuator.release_all_held(0x2002).is_err());
        assert_eq!(actuator.held_keys(), vec![0x57]);
        assert!(!actuator.is_clean());
        assert!(actuator.verify_cleanup().is_err());

        assert_eq!(actuator.release_all_held(0x2002).expect("retry"), 1);
        assert!(actuator.verify_cleanup().is_ok());
    }

    #[test]
    fn test_emergency_release_all_held_multi_input() {
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig::default());

        // Latch W (0x57), D (0x44), and Right Click (1)
        actuator
            .dispatch_event(0x2002, &InputEvent::KeyDown { key_code: 0x57 })
            .unwrap();
        actuator
            .dispatch_event(0x2002, &InputEvent::KeyDown { key_code: 0x44 })
            .unwrap();
        actuator
            .dispatch_event(0x2002, &InputEvent::MouseDown { button: 1 })
            .unwrap();

        assert_eq!(actuator.held_key_count(), 2);
        assert_eq!(actuator.held_button_count(), 1);
        assert!(!actuator.is_clean());

        // Command emergency release
        let released = actuator
            .release_all_held(0x2002)
            .expect("Emergency release failed");
        assert_eq!(released, 3);
        assert!(actuator.is_clean());
        assert_eq!(actuator.total_emergency_releases(), 1);
        assert!(actuator.verify_cleanup().is_ok());

        // Verify all 3 Up messages were emitted to backend
        let events = mock.recorded_events();
        assert_eq!(events.len(), 6); // 3 down + 3 up
        let up_key_count = events
            .iter()
            .filter(|e| matches!(e, MockRawEvent::KeyUp { .. }))
            .count();
        let up_mouse_count = events
            .iter()
            .filter(|e| matches!(e, MockRawEvent::MouseUp { .. }))
            .count();
        assert_eq!(up_key_count, 2);
        assert_eq!(up_mouse_count, 1);
    }

    #[test]
    fn test_batch_dispatch_auto_release_on_error() {
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig {
            auto_release_on_error: true,
            ..Default::default()
        });

        // Set up batch: Down(W), Down(A), Down(S)
        let batch = vec![
            InputEvent::KeyDown { key_code: 0x57 }, // W
            InputEvent::KeyDown { key_code: 0x41 }, // A
            InputEvent::KeyDown { key_code: 0x53 }, // S
        ];

        // First two succeed; third will fail
        actuator.dispatch_event(0x3003, &batch[0]).unwrap();
        actuator.dispatch_event(0x3003, &batch[1]).unwrap();

        assert_eq!(actuator.held_key_count(), 2);

        // Inject backend failure
        mock.set_fail_next(true);

        let err = actuator.dispatch_event(0x3003, &batch[2]);
        assert!(err.is_err());

        // Because auto_release_on_error is enabled, all previously held keys must be released!
        assert!(actuator.is_clean());
        assert!(actuator.verify_cleanup().is_ok());
    }

    #[test]
    fn test_default_config_enforces_foreground_by_default() {
        let cfg = SafeActuatorConfig::default();
        assert!(cfg.enforce_foreground);
        assert!(cfg.auto_release_on_error);

        let (actuator, mock) = FailSafeInputActuator::new_mock(cfg);
        let target_hwnd = 0x4005;
        mock.set_foreground(Some(0x9999));
        let res = actuator.dispatch_event(target_hwnd, &InputEvent::KeyDown { key_code: 0x57 });
        assert!(matches!(res, Err(PlatformError::AccessDenied(_))));
        assert!(actuator.is_clean());
    }

    #[test]
    fn test_foreground_enforcement_blocks_and_cleans() {
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig {
            enforce_foreground: true,
            auto_release_on_error: true,
            ..Default::default()
        });

        let target_hwnd = 0x4004;
        mock.set_foreground(Some(target_hwnd));

        // Latch key while window is in foreground
        actuator
            .dispatch_event(target_hwnd, &InputEvent::KeyDown { key_code: 0x57 })
            .expect("Foreground dispatch should succeed");
        assert_eq!(actuator.held_key_count(), 1);

        // Focus changes to another window (e.g. 0x9999)
        mock.set_foreground(Some(0x9999));

        // Next dispatch must be rejected with AccessDenied and clean up held keys
        let res = actuator.dispatch_event(target_hwnd, &InputEvent::KeyDown { key_code: 0x41 });
        match res {
            Err(PlatformError::AccessDenied(msg)) => {
                assert!(msg.contains("does not hold OS foreground focus"));
            }
            _ => panic!(
                "Expected AccessDenied error when foreground focus lost, got: {:?}",
                res
            ),
        }

        // Keys were automatically cleaned up
        assert!(actuator.is_clean());
    }

    #[test]
    fn test_input_lease_validation_and_expiration() {
        let (actuator, _) = FailSafeInputActuator::new_mock(SafeActuatorConfig::default());
        let target_hwnd = 0x5005;

        // Acquire lease: valid from 1000ms to 1500ms
        let lease = InputLeaseToken::acquire(99, "nav_agent", 1000, 500);

        // 1. Dispatch within valid window (1200ms)
        let res1 = actuator.dispatch_with_lease(
            target_hwnd,
            &InputEvent::KeyPress { key_code: 0x57 },
            &lease,
            1200,
        );
        assert!(res1.is_ok());
        assert!(actuator.is_clean());

        // 2. Dispatch past expiration (1600ms)
        let res2 = actuator.dispatch_with_lease(
            target_hwnd,
            &InputEvent::KeyPress { key_code: 0x57 },
            &lease,
            1600,
        );
        match res2 {
            Err(PlatformError::AccessDenied(msg)) => {
                assert!(msg.contains("has expired or is invalid"));
            }
            _ => panic!("Expected AccessDenied for expired lease, got: {:?}", res2),
        }
    }

    #[test]
    fn test_drop_cleanup_guarantee() {
        let mock = Arc::new(MockRawBackend::new());
        {
            let actuator = FailSafeInputActuator::new_with_backend(
                mock.clone(),
                SafeActuatorConfig::default(),
            );
            actuator
                .dispatch_event(0x6006, &InputEvent::KeyDown { key_code: 0x57 })
                .unwrap();
            actuator
                .dispatch_event(0x6006, &InputEvent::MouseDown { button: 0 })
                .unwrap();
            assert!(!actuator.is_clean());
            // actuator drops here out of scope!
        }

        // Verify that Drop released both inputs to the backend
        let events = mock.recorded_events();
        assert_eq!(events.len(), 4); // Down(W), Down(btn), Up(W), Up(btn)
        let up_events = events
            .iter()
            .filter(|e| matches!(e, MockRawEvent::KeyUp { .. } | MockRawEvent::MouseUp { .. }))
            .count();
        assert_eq!(up_events, 2);
    }

    #[test]
    fn test_scancode_mapping_lparam_and_modifier_neutralizer() {
        let w = vk_to_scancode(0x57).expect("W scancode");
        assert_eq!((w.scancode, w.extended), (0x11, false));
        let up_arrow = vk_to_scancode(0x26).expect("Up arrow scancode");
        assert_eq!((up_arrow.scancode, up_arrow.extended), (0x48, true));

        let lp_down = lparam_for_key(0x26, false) as usize;
        assert_ne!(
            lp_down & (1 << 24),
            0,
            "extended bit must be set for arrows"
        );
        assert_eq!((lp_down >> 16) & 0xFF, 0x48);

        let leaked = PreLeaseModifierState {
            alt_held: true,
            ctrl_held: true,
            ..Default::default()
        };
        assert_eq!(leaked.neutralizer_releases(), vec![0x12, 0x11]);
    }

    #[test]
    fn test_dispatch_verified_manifest_action_enforces_verified_status_and_lease() {
        let mock = Arc::new(MockRawBackend::default());
        let actuator =
            FailSafeInputActuator::new_with_backend(mock.clone(), SafeActuatorConfig::default());
        let lease = InputLeaseToken::acquire(1, "rust-host", 0, 1000);
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "requires_functions": {
                    "MoveForward": { "trigger": { "Key": 87 }, "revision": 1, "status": "Verified", "provenance": "ManualSeed" },
                    "Attack": { "trigger": { "MouseButton": 1 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" }
                }
            }"#,
        )
        .unwrap();

        assert!(actuator
            .dispatch_verified_manifest_action(&manifest, "Attack", 0x1001, &lease, 100)
            .is_err());
        actuator
            .dispatch_verified_manifest_action(&manifest, "MoveForward", 0x1001, &lease, 100)
            .expect("verified MoveForward dispatches");
        assert_eq!(mock.recorded_events().len(), 2);
        assert!(actuator.is_clean());

        actuator
            .dispatch_relative_look(0x1001, 45, -10, &lease, 100)
            .expect("relative look");
        assert!(matches!(
            mock.recorded_events().last(),
            Some(MockRawEvent::RelativeMouseMove {
                hwnd: 0x1001,
                dx: 45,
                dy: -10
            })
        ));

        let unlocked = CursorLockGuard {
            pointer_locked: false,
            foreground_verified: true,
            max_step_px: 120,
        };
        assert!(actuator
            .dispatch_guarded_relative_look(0x1001, 20, 0, &unlocked, &lease, 100)
            .is_err());
        let locked = CursorLockGuard {
            pointer_locked: true,
            foreground_verified: true,
            max_step_px: 50,
        };
        let clamped = actuator
            .dispatch_guarded_relative_look(0x1001, 200, -10, &locked, &lease, 100)
            .expect("locked relative look");
        assert_eq!(clamped, (50, -10));
    }

    #[test]
    fn failed_mouse_up_retains_held_button_and_release_all_keys_propagates_error() {
        struct FailingMouseUpBackend;
        impl RawInputBackend for FailingMouseUpBackend {
            fn post_key_down(&self, _: u64, _: u32) -> Result<(), PlatformError> {
                Ok(())
            }
            fn post_key_up(&self, _: u64, _: u32) -> Result<(), PlatformError> {
                Ok(())
            }
            fn post_mouse_move(&self, _: u64, _: i32, _: i32) -> Result<(), PlatformError> {
                Ok(())
            }
            fn post_mouse_down(&self, _: u64, _: u8, _: i32, _: i32) -> Result<(), PlatformError> {
                Ok(())
            }
            fn post_mouse_up(&self, _: u64, _: u8, _: i32, _: i32) -> Result<(), PlatformError> {
                Err(PlatformError::ActuationFailed("mouse up blocked".into()))
            }
            fn is_window_foreground(&self, _: u64) -> bool {
                true
            }
        }

        let actuator = FailSafeInputActuator::new_with_backend(
            Arc::new(FailingMouseUpBackend),
            SafeActuatorConfig {
                auto_release_on_error: false,
                min_sleep_clamp_ms: 0,
                ..SafeActuatorConfig::default()
            },
        );
        actuator
            .dispatch_event(0x1001, &InputEvent::MouseDown { button: 0 })
            .unwrap();
        assert!(!actuator.is_clean());
        assert!(actuator
            .dispatch_event(0x1001, &InputEvent::MouseUp { button: 0 })
            .is_err());
        assert!(
            !actuator.is_clean(),
            "failed MouseUp must retain held button"
        );
        assert!(
            actuator.release_all_keys().is_err(),
            "release_all_keys must propagate failed release"
        );
    }

    #[test]
    fn a_key_the_backend_cannot_send_is_refused_without_being_left_held() {
        // P-14 live (2026-12-09): F13 (0x7C) has no scan code; the old path tracked it as held,
        // its release could never be sent, and the lease release then failed.
        struct NoF13Backend;
        impl RawInputBackend for NoF13Backend {
            fn post_key_down(&self, _: u64, k: u32) -> Result<(), PlatformError> {
                if k == 0x7C {
                    Err(PlatformError::ActuationFailed("no scan code".into()))
                } else {
                    Ok(())
                }
            }
            fn post_key_up(&self, h: u64, k: u32) -> Result<(), PlatformError> {
                self.post_key_down(h, k)
            }
            fn post_mouse_move(&self, _: u64, _: i32, _: i32) -> Result<(), PlatformError> {
                Ok(())
            }
            fn post_mouse_down(&self, _: u64, _: u8, _: i32, _: i32) -> Result<(), PlatformError> {
                Ok(())
            }
            fn post_mouse_up(&self, _: u64, _: u8, _: i32, _: i32) -> Result<(), PlatformError> {
                Ok(())
            }
            fn is_window_foreground(&self, _: u64) -> bool {
                true
            }
            fn can_send_key(&self, k: u32) -> bool {
                k != 0x7C
            }
        }
        let actuator = FailSafeInputActuator::new_with_backend(
            Arc::new(NoF13Backend),
            SafeActuatorConfig {
                auto_release_on_error: false,
                min_sleep_clamp_ms: 0,
                ..SafeActuatorConfig::default()
            },
        );
        for ev in [
            InputEvent::KeyDown { key_code: 0x7C },
            InputEvent::KeyPress { key_code: 0x7C },
        ] {
            assert!(actuator.dispatch_event(0x1001, &ev).is_err());
            assert!(actuator.is_clean(), "{ev:?} left the key held");
        }
        assert!(actuator.release_all_keys().is_ok());
        // A sendable key still works and is released.
        actuator
            .dispatch_event(0x1001, &InputEvent::KeyPress { key_code: 0x57 })
            .unwrap();
        assert!(actuator.is_clean());
    }

    #[test]
    fn exact_generation_revoke_orders_zero_down_when_revoke_wins_and_one_up_when_down_wins() {
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig {
            enforce_foreground: true,
            auto_release_on_error: true,
            min_sleep_clamp_ms: 0,
            ..Default::default()
        });
        let hwnd = 0x7777;
        mock.set_foreground(Some(hwnd));

        // Case 1: Revoke wins before KeyDown -> deterministic zero KeyDown and zero KeyUp.
        actuator.activate_lease_generation(1).expect("gen 1");
        let released = actuator
            .revoke_lease_generation(hwnd, 1)
            .expect("revoke gen 1");
        assert_eq!(released, 0);
        let denied = actuator.dispatch_event(hwnd, &InputEvent::KeyDown { key_code: 0x57 });
        assert!(matches!(denied, Err(PlatformError::AccessDenied(_))));
        assert!(
            mock.recorded_events().is_empty(),
            "zero OS events when revoke wins: {:?}",
            mock.recorded_events()
        );
        assert!(actuator.is_clean());

        // Case 2: KeyDown wins before revoke -> one KeyDown + one acknowledged KeyUp, and delayed
        // timed KeyUp from the interrupted step emits zero duplicate KeyUp events.
        actuator.activate_lease_generation(2).expect("gen 2");
        actuator
            .dispatch_event(hwnd, &InputEvent::KeyDown { key_code: 0x57 })
            .expect("W down under gen 2");
        assert_eq!(actuator.held_key_count(), 1);
        let released_gen2 = actuator
            .revoke_lease_generation(hwnd, 2)
            .expect("revoke gen 2 releases W");
        assert_eq!(released_gen2, 1);
        assert!(actuator.is_clean());
        let dup_up = actuator.dispatch_event(hwnd, &InputEvent::KeyUp { key_code: 0x57 });
        assert!(matches!(dup_up, Err(PlatformError::AccessDenied(_))));
        assert_eq!(
            mock.recorded_events(),
            vec![
                MockRawEvent::KeyDown {
                    hwnd,
                    key_code: 0x57
                },
                MockRawEvent::KeyUp {
                    hwnd,
                    key_code: 0x57
                },
            ]
        );

        // Case 3: Delayed revoke for prior generation (gen 2) while gen 3 holds W is refused
        // without releasing gen 3's held key.
        actuator.activate_lease_generation(3).expect("gen 3");
        actuator
            .dispatch_event(hwnd, &InputEvent::KeyDown { key_code: 0x57 })
            .expect("W down under gen 3");
        let stale = actuator.revoke_lease_generation(hwnd, 2);
        assert!(matches!(stale, Err(PlatformError::AccessDenied(_))));
        assert_eq!(actuator.held_key_count(), 1, "gen 3 key must remain held");
        assert_eq!(
            actuator
                .revoke_lease_generation(hwnd, 3)
                .expect("revoke gen 3"),
            1
        );
        assert!(actuator.is_clean());
    }

    #[test]
    fn wait_for_foreground_and_countdown_waits_then_completes_or_times_out() {
        use std::sync::atomic::{AtomicU64, Ordering};

        let cfg = SafeActuatorConfig {
            min_sleep_clamp_ms: 0,
            ..Default::default()
        };
        assert_eq!(cfg.wait_for_focus_timeout_ms, 60_000);
        assert_eq!(cfg.pre_dispatch_countdown_ms, 3_000);

        let (actuator, mock) = FailSafeInputActuator::new_mock(cfg);
        let hwnd = 0x8888;
        mock.set_foreground(Some(0x9999));

        // Negative: times out fail-closed when target never regains focus within budget.
        let ticks = AtomicU64::new(0);
        let timeout_err = actuator.wait_for_foreground_and_countdown(
            hwnd,
            40,
            20,
            || ticks.fetch_add(25, Ordering::Relaxed),
            || false,
        );
        assert!(matches!(timeout_err, Err(PlatformError::AccessDenied(_))));

        // Negative: immediate abort when hard-stop / stop latch is set.
        let abort_err = actuator.wait_for_foreground_and_countdown(hwnd, 5_000, 20, || 0, || true);
        assert!(matches!(abort_err, Err(PlatformError::AccessDenied(_))));

        // Positive: starts unfocused, regains focus after 2 ticks, then completes 50 ms countdown.
        let ticks2 = AtomicU64::new(0);
        let mock_pos = Arc::clone(&mock);
        actuator
            .wait_for_foreground_and_countdown(
                hwnd,
                2_000,
                50,
                || {
                    let t = ticks2.fetch_add(25, Ordering::Relaxed);
                    if t >= 50 {
                        mock_pos.set_foreground(Some(hwnd));
                    }
                    t
                },
                || false,
            )
            .expect("regaining focus within budget must complete countdown");
    }

    #[test]
    fn dispatch_verified_manifest_action_with_hold_dwells_and_releases_on_abort() {
        use maelstrom_core::adapter_manifest::AdapterManifest;
        use std::sync::atomic::{AtomicU64, Ordering};

        let cfg = SafeActuatorConfig {
            min_sleep_clamp_ms: 0,
            ..Default::default()
        };
        let (actuator, mock) = FailSafeInputActuator::new_mock(cfg);
        let hwnd = 0x7777;
        mock.set_foreground(Some(hwnd));

        let manifest = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "requires_functions": {
                    "MoveForward": { "trigger": { "Key": 87 }, "revision": 1, "status": "Verified", "provenance": "ManualSeed" }
                }
            }"#,
        )
        .expect("valid manifest json");
        let lease = InputLeaseToken::acquire(1, "test-hold", 0, 5_000);

        // Positive: 75 ms hold presses W, dwells >= 75 ms, and releases cleanly.
        let t = AtomicU64::new(0);
        let held = actuator
            .dispatch_verified_manifest_action_with_hold(
                &manifest,
                "MoveForward",
                hwnd,
                &lease,
                100,
                75,
                || t.fetch_add(25, Ordering::Relaxed),
                || false,
            )
            .expect("75 ms hold succeeds");
        assert!(held >= 75);
        assert!(actuator.is_clean(), "key must be released after hold dwell");

        // Negative: mid-hold takeover abort immediately releases held W and returns AccessDenied.
        let t2 = AtomicU64::new(0);
        let err = actuator.dispatch_verified_manifest_action_with_hold(
            &manifest,
            "MoveForward",
            hwnd,
            &lease,
            200,
            75,
            || t2.fetch_add(10, Ordering::Relaxed),
            || t2.load(Ordering::Relaxed) >= 20,
        );
        assert!(matches!(err, Err(PlatformError::AccessDenied(_))));
        assert!(
            actuator.is_clean(),
            "mid-hold abort must release all held inputs fail-closed"
        );

        // A lease that expires during the hold ends it: valid at the start (4_900 of 5_000),
        // expired 150 ms into a 1_000 ms hold. Before the 2026-12-09 fix this held to the end.
        let t3 = AtomicU64::new(0);
        let err = actuator.dispatch_verified_manifest_action_with_hold(
            &manifest,
            "MoveForward",
            hwnd,
            &lease,
            4_900,
            1_000,
            || t3.fetch_add(10, Ordering::Relaxed),
            || false,
        );
        assert!(
            matches!(err, Err(PlatformError::AccessDenied(_))),
            "{err:?}"
        );
        assert!(
            t3.load(Ordering::Relaxed) < 400,
            "the hold ran past the lease"
        );
        assert!(actuator.is_clean(), "an expired lease must release the key");

        // The same holds for the mode-gated hold (Calibrate may hold a Verified binding).
        let t4 = AtomicU64::new(0);
        let err = actuator.dispatch_manifest_action_for_mode_with_hold(
            &manifest,
            "MoveForward",
            maelstrom_core::onboard_packet::OnboardPermissionMode::Calibrate,
            hwnd,
            &lease,
            4_900,
            1_000,
            || t4.fetch_add(10, Ordering::Relaxed),
            || false,
        );
        assert!(
            matches!(err, Err(PlatformError::AccessDenied(_))),
            "{err:?}"
        );
        assert!(actuator.is_clean());
    }

    /// Walking while turning: the key goes down once, looks arrive every `every_ms` while it
    /// is held, then the key comes up; oversized steps are clamped; a takeover releases the key.
    #[test]
    fn a_hold_with_look_turns_while_the_key_is_down_and_fails_closed() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let cfg = SafeActuatorConfig {
            min_sleep_clamp_ms: 0,
            ..Default::default()
        };
        let (actuator, mock) = FailSafeInputActuator::new_mock(cfg);
        let hwnd = 0x7779;
        mock.set_foreground(Some(hwnd));
        let lease = InputLeaseToken::acquire(1, "test-look-hold", 0, 10_000);
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","requires_functions":{
            "MoveForward":{"trigger":{"Key":87},"revision":1,"status":"Verified","provenance":"ManualSeed"}}}"#,
        )
        .expect("manifest");
        let look = LookSchedule::constant(5, 0, 100, 500, 50);
        let t = AtomicU64::new(0);
        let (held, looks) = actuator
            .dispatch_manifest_action_for_mode_with_hold_and_look(
                &manifest,
                "MoveForward",
                maelstrom_core::onboard_packet::OnboardPermissionMode::Calibrate,
                hwnd,
                &lease,
                100,
                500,
                Some(&look),
                &[],
                || t.fetch_add(10, Ordering::Relaxed),
                || false,
            )
            .expect("hold with look");
        assert!(held >= 500);
        assert_eq!(looks, 5, "one look per 100 ms of a 500 ms hold");
        let ev = mock.recorded_events();
        assert!(matches!(
            ev.first(),
            Some(MockRawEvent::KeyDown { key_code: 87, .. })
        ));
        assert!(matches!(
            ev.last(),
            Some(MockRawEvent::KeyUp { key_code: 87, .. })
        ));
        let moves = ev
            .iter()
            .filter(|e| matches!(e, MockRawEvent::RelativeMouseMove { dx: 5, dy: 0, .. }))
            .count();
        assert_eq!(moves, 5);
        assert!(actuator.is_clean());

        // A look step past the bound is clamped to it (the guard's existing rule).
        mock.clear_events();
        let t2 = AtomicU64::new(0);
        actuator
            .dispatch_manifest_action_for_mode_with_hold_and_look(
                &manifest,
                "MoveForward",
                maelstrom_core::onboard_packet::OnboardPermissionMode::Calibrate,
                hwnd,
                &lease,
                100,
                200,
                Some(&LookSchedule::constant(500, 0, 100, 200, 50)),
                &[],
                || t2.fetch_add(10, Ordering::Relaxed),
                || false,
            )
            .expect("clamped look");
        assert!(mock
            .recorded_events()
            .iter()
            .all(|e| !matches!(e, MockRawEvent::RelativeMouseMove { dx, .. } if *dx != 50)));

        // A takeover mid-hold stops the turn and releases the key.
        let t3 = AtomicU64::new(0);
        let err = actuator.dispatch_manifest_action_for_mode_with_hold_and_look(
            &manifest,
            "MoveForward",
            maelstrom_core::onboard_packet::OnboardPermissionMode::Calibrate,
            hwnd,
            &lease,
            100,
            1_000,
            Some(&look),
            &[],
            || t3.fetch_add(10, Ordering::Relaxed),
            || t3.load(Ordering::Relaxed) > 250,
        );
        assert!(
            matches!(err, Err(PlatformError::AccessDenied(_))),
            "{err:?}"
        );
        assert!(
            actuator.is_clean(),
            "an aborted look-hold must release the key"
        );
    }

    /// An eased turn sums exactly to its totals, starts and ends slow, peaks in the middle,

    /// A sprinting walk with a jump: W and Ctrl go down together, Space is tapped at 200 ms
    /// for 80 ms, all three come up at the end; an unknown chord key sends nothing at all.
    #[test]
    fn a_chord_holds_sprint_and_taps_jump_during_the_walk() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let cfg = SafeActuatorConfig {
            min_sleep_clamp_ms: 0,
            ..Default::default()
        };
        let (actuator, mock) = FailSafeInputActuator::new_mock(cfg);
        let hwnd = 0x777b;
        mock.set_foreground(Some(hwnd));
        let lease = InputLeaseToken::acquire(1, "test-chord", 0, 10_000);
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","requires_functions":{
            "MoveForward":{"trigger":{"Key":87},"revision":1,"status":"Verified","provenance":"ManualSeed"},
            "Sprint":{"trigger":{"Key":162},"revision":1,"status":"Candidate","provenance":"ManualSeed"},
            "Jump":{"trigger":{"Key":32},"revision":1,"status":"Candidate","provenance":"ManualSeed"}}}"#,
        )
        .expect("manifest");
        let chord = [
            ChordPart {
                action_id: "Sprint".into(),
                at_ms: 0,
                hold_ms: None,
            },
            ChordPart {
                action_id: "Jump".into(),
                at_ms: 200,
                hold_ms: Some(80),
            },
        ];
        let t = AtomicU64::new(0);
        actuator
            .dispatch_manifest_action_for_mode_with_hold_and_look(
                &manifest,
                "MoveForward",
                maelstrom_core::onboard_packet::OnboardPermissionMode::Calibrate,
                hwnd,
                &lease,
                100,
                500,
                None,
                &chord,
                || t.fetch_add(10, Ordering::Relaxed),
                || false,
            )
            .expect("chord");
        let keys: Vec<(bool, u32)> = mock
            .recorded_events()
            .iter()
            .filter_map(|e| match e {
                MockRawEvent::KeyDown { key_code, .. } => Some((true, *key_code)),
                MockRawEvent::KeyUp { key_code, .. } => Some((false, *key_code)),
                _ => None,
            })
            .collect();
        assert_eq!(
            keys,
            vec![
                (true, 87),
                (true, 162),
                (true, 32),
                (false, 32),
                (false, 87),
                (false, 162)
            ]
        );
        assert!(actuator.is_clean());
        // Play may not press the Candidate Sprint; nothing goes down.
        mock.clear_events();
        let err = actuator.dispatch_manifest_action_for_mode_with_hold_and_look(
            &manifest,
            "MoveForward",
            maelstrom_core::onboard_packet::OnboardPermissionMode::Play,
            hwnd,
            &lease,
            100,
            500,
            None,
            &chord,
            || t.fetch_add(10, Ordering::Relaxed),
            || false,
        );
        assert!(err.is_err());
        assert!(
            mock.recorded_events().is_empty(),
            "a refused chord sends nothing"
        );
    }
    /// and a smooth TurnCamera sends it as small steps, not one jump.
    #[test]
    fn an_eased_look_ramps_in_and_out_and_sums_to_its_total() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let s = LookSchedule::eased(300, -40, 600, 200, 8, 100);
        assert_eq!(s.total(), (300, -40));
        let first = s.steps.first().unwrap().dx.abs();
        let last = s.steps.last().unwrap().dx.abs();
        let peak = s.steps.iter().map(|x| x.dx.abs()).max().unwrap();
        assert!(
            first <= 2 && last <= 2,
            "ramps start/end slow: {first} {last}"
        );
        assert!(
            (5..=8).contains(&peak),
            "cruise near 300/(600-200) per 8 ms: {peak}"
        );
        // Odd and negative totals, zero ramp, and a ramp past half the duration all still sum.
        for (dx, dur, ramp) in [(-7, 100, 0), (1, 1000, 5000), (2789, 1500, 400)] {
            assert_eq!(
                LookSchedule::eased(dx, 0, dur, ramp, 8, 400).total(),
                (dx, 0)
            );
        }
        // Closed shapes come back to the start, move both axes, and stay within the radius.
        for shape in [LookShape::Circle, LookShape::FigureEight] {
            let c = LookSchedule::shape(shape, 200.0, 2000, 400, 8, 400);
            assert_eq!(c.total(), (0, 0), "{shape:?} closes");
            let (mut x, mut y, mut max_x, mut max_y) = (0i32, 0i32, 0i32, 0i32);
            for st in &c.steps {
                (x, y) = (x + st.dx, y + st.dy);
                (max_x, max_y) = (max_x.max(x.abs()), max_y.max(y.abs()));
            }
            assert!((199..=201).contains(&max_x), "{shape:?} x reach {max_x}");
            let want_y = if shape == LookShape::Circle { 400 } else { 100 };
            assert!(
                (want_y - 1..=want_y + 1).contains(&max_y),
                "{shape:?} y {max_y}"
            );
        }

        let cfg = SafeActuatorConfig {
            min_sleep_clamp_ms: 0,
            ..Default::default()
        };
        let (actuator, mock) = FailSafeInputActuator::new_mock(cfg);
        let hwnd = 0x777a;
        mock.set_foreground(Some(hwnd));
        let lease = InputLeaseToken::acquire(1, "test-eased", 0, 10_000);
        let t = AtomicU64::new(0);
        let (_, sent) = actuator
            .dispatch_look_schedule(
                hwnd,
                &s,
                &lease,
                100,
                || t.fetch_add(8, Ordering::Relaxed),
                || false,
            )
            .expect("eased look");
        let moves: Vec<i32> = mock
            .recorded_events()
            .iter()
            .filter_map(|e| match e {
                MockRawEvent::RelativeMouseMove { dx, .. } => Some(*dx),
                _ => None,
            })
            .collect();
        assert_eq!(moves.len() as u32, sent);
        assert_eq!(moves.iter().sum::<i32>(), 300);
        assert!(moves.len() > 40, "many small steps: {}", moves.len());
    }
    #[test]
    fn long_hover_click_uses_the_qualified_timing_and_checks_before_the_button_goes_down() {
        let cfg = SafeActuatorConfig {
            min_sleep_clamp_ms: 0,
            ..Default::default()
        };
        let (actuator, mock) = FailSafeInputActuator::new_mock(cfg);
        let hwnd = 0x7778;
        mock.set_foreground(Some(hwnd));
        let lease = InputLeaseToken::acquire(1, "test-hover", 0, 10_000);
        actuator
            .dispatch_long_hover_client_click(hwnd, 40, 50, &lease, 100, || false)
            .expect("hover click under a live lease");
        let downs = mock
            .recorded_events()
            .iter()
            .filter(|e| matches!(e, MockRawEvent::MouseDown { .. }))
            .count();
        assert_eq!(downs, 1);
        assert!(actuator.is_clean());
        // A lease that runs out during the hover never presses the button.
        let (actuator, mock) = FailSafeInputActuator::new_mock(SafeActuatorConfig {
            min_sleep_clamp_ms: 0,
            ..Default::default()
        });
        mock.set_foreground(Some(hwnd));
        let short = InputLeaseToken::acquire(2, "test-hover", 0, 500);
        assert!(actuator
            .dispatch_long_hover_client_click(hwnd, 40, 50, &short, 100, || false)
            .is_err());
        assert!(!mock
            .recorded_events()
            .iter()
            .any(|e| matches!(e, MockRawEvent::MouseDown { .. })));
        // The timings are the qualified ones, not shortened.
        assert_eq!(
            (HOVER_WIGGLE_GAP_MS, HOVER_SETTLE_MS, HOVER_CLICK_HOLD_MS),
            (200, 200, 120)
        );
    }
}
