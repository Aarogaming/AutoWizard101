//! `maelstrom-platform`: Platform-specific client attachment, window tracking,
//! and adherence to the November 10 W101 client-side exception boundaries.
//!
//! # Safety Invariants (`W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Network manipulation (packet crafting/injection/interception) is EXCLUDED.
//! 2. Installed on-disk game files remain strictly READ-ONLY.
//! 3. Process reads, hooks, and injection must be scoped, cancellable, and owned by a single input lease.
//! 4. UI/visual operations remain independently usable as a fallback and ground truth.

pub mod adapter_sensors;
pub mod attachment_lifecycle;
pub mod audit_chain;
pub mod autocalibrate;
pub mod bedrock_build;
pub mod build_diff;
pub mod calibration;
pub mod calibration_runner;
pub mod cli_dispatcher;
#[cfg(feature = "w101-builtin")]
pub mod cli_session;
pub mod client_build;
pub mod client_memory;
pub mod client_preflight;
pub mod client_probe;
#[cfg(feature = "w101-builtin")]
pub mod combat_fusion;
pub mod data_server;
pub mod deck_pipe_server;
pub mod deckbook_overlay;
pub mod desktop_uia;
pub mod dodge_world;
pub mod fixture_integrity;
pub mod focus_supervisor;
pub mod font_bootstrap;
pub mod frame_inspect;
pub mod hardware_probe;
#[cfg(feature = "w101-builtin")]
pub mod host_telemetry;
pub mod hud_discovery;
pub mod hud_scale;
pub mod human_pace;
pub mod icon_gauge;
pub mod input_lease;
pub mod keybind_import;
pub mod knowledge_db;
pub mod leaf_executor;
pub mod legacy_asset_catalog;
pub mod ll_input_hooks;
pub mod local_inference_transport;
pub mod loop_timing;
#[cfg(feature = "w101-builtin")]
pub mod macro_cli;
pub mod marionette;
pub mod mc_achievement_ops;
pub mod mcp_host;
pub mod measured_step;
pub mod menu_vlm;
pub mod minecraft_save;
pub mod module_registries;
pub mod mpck_tools;
pub mod nav_controller;
pub mod navigation_inspect;
pub mod observed_control;
pub mod ocr_words;
pub mod offline_core_tools;
pub mod offline_diego_tools;
pub mod offline_game_pack;
pub mod offline_inspect;
pub mod offline_menu_tools;
pub mod offline_platform_tools;
pub mod offline_reflex_tools;
pub mod offline_vision_tools;
pub mod onboard_attach;
pub mod operation_scheduler;
pub mod overlay_renderer;
pub mod overlay_window;
#[cfg(feature = "w101-builtin")]
pub mod platform_runner;
pub mod position_hud;
pub mod position_plausibility;
pub mod trial_burst;
pub mod entity_sight;
pub mod bedrock_codex;
pub mod memory_carry_host;
pub mod memory_scan;
pub mod remote_gateway;
pub mod replay_harness;
pub mod replay_index;
pub mod resident_data_plane;
pub mod rust_installer;
pub mod safe_input_actuator;
pub mod scoped_hook;
pub mod screen_carry_host;
pub mod session_lifecycle;
pub mod soak_harness;
pub mod steward_provider;
pub mod telemetry_oracle;
#[cfg(feature = "w101-builtin")]
pub mod trace_recorder;
pub mod tray_host;
pub mod user_input_lease;
pub mod virtual_gamepad;
pub mod visual_invariant;
pub mod wasapi_loopback;
pub mod wasm_adapter;
pub mod wgc_capture;
pub mod win_edge_guards;
pub mod winrt_ocr;

pub use deckbook_overlay::{
    calculate_book_bounds, calculate_dock_bounds, dpi_scale_factor, normalized_to_screen,
    screen_to_normalized, win32_overlay_flags, DeckbookOverlayCoordinator, DeckbookOverlayEvent,
    DeckbookVisibilityPolicy, PhysicalRect,
};
#[cfg(windows)]
pub use focus_supervisor::WindowsFocusController;
pub use focus_supervisor::{
    EvasiveAction, FocusState, FocusStepOutput, FocusSupervisor, FocusSupervisorConfig,
    InvertedSafetyPolicy, MockFocusController, WindowFocusController,
};
pub use overlay_renderer::{
    color_bgra, hex_to_bgra, school_to_bgra, OverlayFrameBuffer, SoftwareOverlayRenderer,
};
#[cfg(windows)]
pub use overlay_window::Win32LayeredWindow;
pub use overlay_window::{DeckbookOverlayManager, MockOverlayWindow, OverlayWindowBackend};
#[cfg(feature = "w101-builtin")]
pub use platform_runner::{
    MockScreenCapturer, MockWindowTracker, PlatformCycleReport, PlatformRunnerConfig,
    PlatformRuntimeRunner,
};
#[cfg(windows)]
pub use safe_input_actuator::WindowsRawBackend;
pub use safe_input_actuator::{
    FailSafeInputActuator, MockRawBackend, MockRawEvent, RawInputBackend, SafeActuatorConfig,
};
#[cfg(windows)]
pub use wgc_capture::WgcOrGdiScreenCapturer;

use maelstrom_core::InputEvent;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("Target window '{0}' not found")]
    WindowNotFound(String),
    #[error("Access denied or permission error: {0}")]
    AccessDenied(String),
    #[error("Network manipulation is strictly prohibited under W101 safety agreement")]
    NetworkManipulationBlocked,
    #[error("Modification of on-disk game files is strictly prohibited")]
    DiskModificationBlocked,
    #[error("Capture error: {0}")]
    CaptureFailed(String),
    #[error("Actuation error: {0}")]
    ActuationFailed(String),
    #[error("Job object error: {0}")]
    JobObjectError(String),
    #[error("Generic platform error: {0}")]
    Generic(String),
}

/// Safe abstraction for window and client-area geometry tracking.
pub trait WindowTracker: Send + Sync {
    fn find_window(&self, title_or_class: &str) -> Result<u64, PlatformError>;
    fn get_client_bounds(&self, hwnd: u64) -> Result<(i32, i32, u32, u32), PlatformError>;
    fn is_in_foreground(&self, hwnd: u64) -> bool;
}

/// Safe abstraction for screen capture.
pub trait ScreenCapturer: Send + Sync {
    fn capture_client_area(&self, hwnd: u64) -> Result<Vec<u8>, PlatformError>;
}

/// Safe abstraction for user input actuation.
pub trait InputActuator: Send + Sync {
    fn dispatch_event(&self, hwnd: u64, event: &InputEvent) -> Result<(), PlatformError>;
    fn release_all_keys(&self) -> Result<(), PlatformError>;
}

/// Enforces November 10 safety invariants before any client-side operation.
pub struct ClientOperationGuard {
    pub client_side_memory_authorized: bool,
}

impl ClientOperationGuard {
    pub fn new(authorized: bool) -> Self {
        Self {
            client_side_memory_authorized: authorized,
        }
    }
    pub fn check_network_allowed(&self) -> Result<(), PlatformError> {
        Err(PlatformError::NetworkManipulationBlocked)
    }
    pub fn check_disk_write_allowed(&self) -> Result<(), PlatformError> {
        Err(PlatformError::DiskModificationBlocked)
    }
}

// ---------------------------------------------------------------------------
// JobObjectGuard implementation – Windows only.
// ---------------------------------------------------------------------------
#[cfg(windows)]
mod windows_job {
    use super::PlatformError;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    #[derive(Debug)]
    pub struct JobObjectGuard {
        job_handle: HANDLE,
    }

    impl JobObjectGuard {
        pub fn new() -> Result<Self, PlatformError> {
            // SAFETY: Creates an anonymous Win32 Job Object and configures `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
            // using a stack-initialized `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` of exact `size_of` length.
            unsafe {
                let job = CreateJobObjectW(None, PCWSTR::null())
                    .map_err(|e| PlatformError::JobObjectError(e.to_string()))?;
                if job.is_invalid() {
                    return Err(PlatformError::JobObjectError(
                        "CreateJobObject returned invalid handle".into(),
                    ));
                }
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
                .map_err(|e| PlatformError::JobObjectError(e.to_string()))?;
                Ok(JobObjectGuard { job_handle: job })
            }
        }
        pub fn assign(&self, process_handle: HANDLE) -> Result<(), PlatformError> {
            // SAFETY: `self.job_handle` is a valid open Job Object handle owned by `self`.
            unsafe {
                AssignProcessToJobObject(self.job_handle, process_handle)
                    .map_err(|e| PlatformError::JobObjectError(e.to_string()))
            }
        }
    }
    impl Drop for JobObjectGuard {
        fn drop(&mut self) {
            // SAFETY: `self.job_handle` was created in `new()` and is closed exactly once on `Drop`.
            unsafe {
                let _ = CloseHandle(self.job_handle);
            }
        }
    }
    #[derive(Debug)]
    pub struct ProcessInfo {
        pub h_process: HANDLE,
        pub h_thread: HANDLE,
    }
    pub fn spawn_suspended(_command: &str, _args: &[&str]) -> Result<ProcessInfo, PlatformError> {
        Err(PlatformError::JobObjectError(
            "spawn_suspended is disabled; launch owned processes through std::process::Command and assign via JobObjectGuard::assign.".into(),
        ))
    }
}

#[cfg(not(windows))]
mod windows_job {
    use super::PlatformError;
    #[derive(Debug)]
    pub struct JobObjectGuard;
    impl JobObjectGuard {
        pub fn new() -> Result<Self, PlatformError> {
            Ok(JobObjectGuard)
        }
        pub fn assign(&self, _process_handle: ()) -> Result<(), PlatformError> {
            Ok(())
        }
    }
    #[derive(Debug)]
    pub struct ProcessInfo {
        pub h_process: (),
        pub h_thread: (),
    }
    pub fn spawn_suspended(_command: &str, _args: &[&str]) -> Result<ProcessInfo, PlatformError> {
        Ok(ProcessInfo {
            h_process: (),
            h_thread: (),
        })
    }
}

pub use windows_job::spawn_suspended;
pub use windows_job::JobObjectGuard;
pub use windows_job::ProcessInfo;

// ---------------------------------------------------------------------------
// Windows implementation of WindowTracker, ScreenCapturer, InputActuator.
// ---------------------------------------------------------------------------
#[cfg(windows)]
mod windows_impl {
    use super::{
        focus_supervisor::WindowFocusController, InputActuator, PlatformError, ScreenCapturer,
        WindowTracker,
    };
    use maelstrom_core::InputEvent;
    use std::ffi::OsStr;
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, FindWindowW, GetClientRect, GetForegroundWindow, IsWindow, PostMessageW,
        SetForegroundWindow, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    };

    pub struct WinWindowTracker;
    impl WindowTracker for WinWindowTracker {
        fn find_window(&self, title_or_class: &str) -> Result<u64, PlatformError> {
            let wide: Vec<u16> = OsStr::new(title_or_class)
                .encode_wide()
                .chain(once(0))
                .collect();
            let pcw = PCWSTR::from_raw(wide.as_ptr());
            // SAFETY: `wide` is NUL-terminated UTF-16 and outlives `FindWindowW`.
            let hwnd = unsafe { FindWindowW(None, pcw) }
                .map_err(|_| PlatformError::WindowNotFound(title_or_class.into()))?;
            if hwnd.0.is_null() {
                Err(PlatformError::WindowNotFound(title_or_class.into()))
            } else {
                Ok(hwnd.0 as usize as u64)
            }
        }
        fn get_client_bounds(&self, hwnd: u64) -> Result<(i32, i32, u32, u32), PlatformError> {
            let hwnd = HWND(hwnd as isize as *mut std::ffi::c_void);
            let mut rect = RECT::default();
            // SAFETY: `rect` is a valid stack `RECT` out-parameter; invalid `hwnd` returns an error.
            unsafe {
                GetClientRect(hwnd, &mut rect)
                    .map_err(|e| PlatformError::Generic(format!("GetClientRect failed: {}", e)))?;
            }
            let width = (rect.right - rect.left).max(0) as u32;
            let height = (rect.bottom - rect.top).max(0) as u32;
            Ok((rect.left, rect.top, width, height))
        }
        fn is_in_foreground(&self, hwnd: u64) -> bool {
            // SAFETY: Read-only Win32 foreground window query.
            let current = unsafe { GetForegroundWindow() };
            current.0 as usize as u64 == hwnd
        }
    }

    impl WindowFocusController for WinWindowTracker {
        fn is_foreground(&self, hwnd: u64) -> bool {
            // SAFETY: Read-only Win32 foreground window query.
            let current = unsafe { GetForegroundWindow() };
            current.0 as usize as u64 == hwnd
        }

        fn snap_foreground(&self, hwnd: u64) -> Result<bool, PlatformError> {
            let target_hwnd = HWND(hwnd as isize as *mut std::ffi::c_void);
            // SAFETY: Standard Win32 focus request on an opaque `HWND`; invalid handles fail closed with `false`.
            unsafe {
                let _ = BringWindowToTop(target_hwnd);
                let set_result = SetForegroundWindow(target_hwnd);
                Ok(set_result.as_bool())
            }
        }

        fn is_valid_window(&self, hwnd: u64) -> bool {
            let target_hwnd = HWND(hwnd as isize as *mut std::ffi::c_void);
            // SAFETY: `IsWindow` safely checks handle table membership without dereferencing pointers.
            unsafe { IsWindow(Some(target_hwnd)).as_bool() }
        }
    }

    pub struct WinScreenCapturer;
    impl ScreenCapturer for WinScreenCapturer {
        fn capture_client_area(&self, hwnd: u64) -> Result<Vec<u8>, PlatformError> {
            let hwnd_val = HWND(hwnd as isize as *mut std::ffi::c_void);
            let mut rect = RECT::default();
            // SAFETY: `rect` is a valid stack `RECT` out-parameter.
            unsafe {
                GetClientRect(hwnd_val, &mut rect)
                    .map_err(|e| PlatformError::CaptureFailed(format!("GetClientRect: {}", e)))?;
            }
            let width = (rect.right - rect.left).max(1);
            let height = (rect.bottom - rect.top).max(1);

            // SAFETY: GDI DC/bitmap handles are checked and deterministically restored/deleted/released
            // on both error and success paths; `buffer` has exact `width * height * 4` byte capacity for 32-bpp `BI_RGB`.
            unsafe {
                let hdc_window = GetDC(Some(hwnd_val));
                if hdc_window.is_invalid() {
                    return Err(PlatformError::CaptureFailed(
                        "GetDC returned null/invalid".into(),
                    ));
                }
                let hdc_mem = CreateCompatibleDC(Some(hdc_window));
                let h_bitmap = CreateCompatibleBitmap(hdc_window, width, height);
                let old_obj = SelectObject(hdc_mem, h_bitmap.into());

                let blt_res = BitBlt(
                    hdc_mem,
                    0,
                    0,
                    width,
                    height,
                    Some(hdc_window),
                    0,
                    0,
                    SRCCOPY,
                );
                if blt_res.is_err() {
                    let _ = SelectObject(hdc_mem, old_obj);
                    let _ = DeleteObject(h_bitmap.into());
                    let _ = DeleteDC(hdc_mem);
                    let _ = ReleaseDC(Some(hwnd_val), hdc_window);
                    return Err(PlatformError::CaptureFailed("BitBlt failed".into()));
                }

                let mut bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height, // top-down
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };

                let mut buffer: Vec<u8> = vec![0u8; (width * height * 4) as usize];
                GetDIBits(
                    hdc_mem,
                    h_bitmap,
                    0,
                    height as u32,
                    Some(buffer.as_mut_ptr() as *mut _),
                    &mut bmi,
                    DIB_RGB_COLORS,
                );

                let _ = SelectObject(hdc_mem, old_obj);
                let _ = DeleteObject(h_bitmap.into());
                let _ = DeleteDC(hdc_mem);
                let _ = ReleaseDC(Some(hwnd_val), hdc_window);

                Ok(buffer)
            }
        }
    }

    pub struct WinInputActuator;
    impl InputActuator for WinInputActuator {
        fn dispatch_event(&self, hwnd: u64, event: &InputEvent) -> Result<(), PlatformError> {
            let hwnd = HWND(hwnd as isize as *mut std::ffi::c_void);
            match event {
                InputEvent::MouseClick { x, y, button } => {
                    let lparam = (*y << 16) | (*x & 0xFFFF);
                    let (down_msg, up_msg, wparam) = match button {
                        2 => (
                            windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONDOWN,
                            windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP,
                            0x0002usize,
                        ),
                        3 => (
                            windows::Win32::UI::WindowsAndMessaging::WM_MBUTTONDOWN,
                            windows::Win32::UI::WindowsAndMessaging::WM_MBUTTONUP,
                            0x0010usize,
                        ),
                        _ => (WM_LBUTTONDOWN, WM_LBUTTONUP, 0x0001usize),
                    };
                    // SAFETY: `PostMessageW` posts value-encoded `WPARAM`/`LPARAM` messages to `hwnd` without pointer aliasing.
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            down_msg,
                            WPARAM(wparam),
                            LPARAM(lparam as isize),
                        );
                        let _ =
                            PostMessageW(Some(hwnd), up_msg, WPARAM(0), LPARAM(lparam as isize));
                    };
                    Ok(())
                }
                InputEvent::MouseMove { x, y } => {
                    let lparam = (*y << 16) | (*x & 0xFFFF);
                    // SAFETY: Value-encoded client `(x, y)` posted via `PostMessageW`.
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_MOUSEMOVE,
                            WPARAM(0),
                            LPARAM(lparam as isize),
                        );
                    };
                    Ok(())
                }
                InputEvent::MouseDown { button } => {
                    // SAFETY: Value-encoded button mask posted via `PostMessageW`.
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_LBUTTONDOWN,
                            WPARAM(*button as usize),
                            LPARAM(0),
                        );
                    };
                    Ok(())
                }
                InputEvent::MouseUp { button } => {
                    // SAFETY: Value-encoded button mask posted via `PostMessageW`.
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_LBUTTONUP,
                            WPARAM(*button as usize),
                            LPARAM(0),
                        );
                    };
                    Ok(())
                }
                InputEvent::KeyPress { key_code } => {
                    // SAFETY: Value-encoded virtual-key down/up posted via `PostMessageW`.
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_KEYDOWN,
                            WPARAM(*key_code as usize),
                            LPARAM(0),
                        );
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_KEYUP,
                            WPARAM(*key_code as usize),
                            LPARAM(0),
                        );
                    };
                    Ok(())
                }
                InputEvent::KeyDown { key_code } => {
                    // SAFETY: Value-encoded virtual-key down posted via `PostMessageW`.
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_KEYDOWN,
                            WPARAM(*key_code as usize),
                            LPARAM(0),
                        );
                    };
                    Ok(())
                }
                InputEvent::KeyUp { key_code } => {
                    // SAFETY: Value-encoded virtual-key up posted via `PostMessageW`.
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_KEYUP,
                            WPARAM(*key_code as usize),
                            LPARAM(0),
                        );
                    };
                    Ok(())
                }
                InputEvent::Sleep { duration_ms } => {
                    std::thread::sleep(std::time::Duration::from_millis(*duration_ms));
                    Ok(())
                }
            }
        }
        fn release_all_keys(&self) -> Result<(), PlatformError> {
            use crate::safe_input_actuator::{RawInputBackend, SendInputScanCodeBackend};
            const MOVEMENT_AND_MOD_VKS: &[u32] = &[
                0x57, 0x41, 0x53, 0x44, // W, A, S, D
                0x25, 0x26, 0x27, 0x28, // Left, Up, Right, Down
                0x20, 0x10, 0x11, 0x12, // Space, Shift, Ctrl, Alt
            ];
            let backend =
                SendInputScanCodeBackend::new(crate::ll_input_hooks::MAELSTROM_LL_EXEMPT_TAG);
            for &vk in MOVEMENT_AND_MOD_VKS {
                if SendInputScanCodeBackend::is_vk_held_os(vk as i32) {
                    backend.post_key_up(0, vk)?;
                }
            }
            Ok(())
        }
    }

    pub struct Platform {
        pub window_tracker: WinWindowTracker,
        pub screen_capturer: WinScreenCapturer,
        pub input_actuator: WinInputActuator,
    }
    impl Platform {
        pub fn new() -> Self {
            Self {
                window_tracker: WinWindowTracker,
                screen_capturer: WinScreenCapturer,
                input_actuator: WinInputActuator,
            }
        }
    }

    impl Default for Platform {
        fn default() -> Self {
            Self::new()
        }
    }

    pub static WINDOW_TRACKER: WinWindowTracker = WinWindowTracker;
    pub static SCREEN_CAPTURER: WinScreenCapturer = WinScreenCapturer;
    pub static INPUT_ACTUATOR: WinInputActuator = WinInputActuator;
}

#[cfg(not(windows))]
mod windows_impl {
    use super::{
        focus_supervisor::WindowFocusController, InputActuator, PlatformError, ScreenCapturer,
        WindowTracker,
    };
    use maelstrom_core::InputEvent;
    #[derive(Debug, Default)]
    pub struct DummyTracker;
    impl WindowTracker for DummyTracker {
        fn find_window(&self, _: &str) -> Result<u64, PlatformError> {
            Err(PlatformError::WindowNotFound("dummy".into()))
        }
        fn get_client_bounds(&self, _: u64) -> Result<(i32, i32, u32, u32), PlatformError> {
            Err(PlatformError::CaptureFailed("dummy".into()))
        }
        fn is_in_foreground(&self, _: u64) -> bool {
            false
        }
    }
    #[derive(Debug, Default)]
    pub struct DummyCapturer;
    impl ScreenCapturer for DummyCapturer {
        fn capture_client_area(&self, _: u64) -> Result<Vec<u8>, PlatformError> {
            Err(PlatformError::CaptureFailed("dummy".into()))
        }
    }
    #[derive(Debug, Default)]
    pub struct DummyActuator;
    impl InputActuator for DummyActuator {
        fn dispatch_event(&self, _: u64, _: &InputEvent) -> Result<(), PlatformError> {
            Err(PlatformError::ActuationFailed("dummy".into()))
        }
        fn release_all_keys(&self) -> Result<(), PlatformError> {
            Ok(())
        }
    }

    pub struct Platform {
        pub window_tracker: DummyTracker,
        pub screen_capturer: DummyCapturer,
        pub input_actuator: DummyActuator,
    }
    impl Platform {
        pub fn new() -> Self {
            Self {
                window_tracker: DummyTracker,
                screen_capturer: DummyCapturer,
                input_actuator: DummyActuator,
            }
        }
    }

    impl Default for Platform {
        fn default() -> Self {
            Self::new()
        }
    }

    pub static WINDOW_TRACKER: DummyTracker = DummyTracker;
    pub static SCREEN_CAPTURER: DummyCapturer = DummyCapturer;
    pub static INPUT_ACTUATOR: DummyActuator = DummyActuator;
}

#[cfg(windows)]
pub use windows_impl::{
    Platform, WinInputActuator, WinScreenCapturer, WinWindowTracker, INPUT_ACTUATOR,
    SCREEN_CAPTURER, WINDOW_TRACKER,
};
#[cfg(not(windows))]
pub use windows_impl::{Platform, INPUT_ACTUATOR, SCREEN_CAPTURER, WINDOW_TRACKER};
