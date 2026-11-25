//! `maelstrom-ffi`: C-ABI bridge exposing `PlatformRuntimeRunner` & `CliSessionExecutor`
//! to the C# `ProjectMaelstrom` host (`IGameAdapter` / `IGamePerceptionProvider`).

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::Arc;

use maelstrom_core::dispatch_supervisor::OperatingMode;
use maelstrom_core::normalized_interaction::{InteractionViewport, NormalizedInteractionScaler};
use maelstrom_platform::cli_session::CliSessionExecutor;
use maelstrom_platform::platform_runner::{
    MockScreenCapturer, MockWindowTracker, PlatformRunnerConfig, PlatformRuntimeRunner,
};
use maelstrom_platform::safe_input_actuator::{
    FailSafeInputActuator, RawInputBackend, SafeActuatorConfig,
};
use maelstrom_platform::PlatformError;
use maelstrom_w101::autonomous_game_engine::AutonomousEngineConfig;
use maelstrom_w101::combat_turn_evaluator::{CombatTurnEvaluator, MagicSchool};

struct FfiNoopBackend;
impl RawInputBackend for FfiNoopBackend {
    fn post_key_down(&self, _hwnd: u64, _key_code: u32) -> Result<(), PlatformError> { Ok(()) }
    fn post_key_up(&self, _hwnd: u64, _key_code: u32) -> Result<(), PlatformError> { Ok(()) }
    fn post_mouse_move(&self, _hwnd: u64, _x: i32, _y: i32) -> Result<(), PlatformError> { Ok(()) }
    fn post_mouse_down(&self, _hwnd: u64, _b: u8, _x: i32, _y: i32) -> Result<(), PlatformError> { Ok(()) }
    fn post_mouse_up(&self, _hwnd: u64, _b: u8, _x: i32, _y: i32) -> Result<(), PlatformError> { Ok(()) }
    fn is_window_foreground(&self, _hwnd: u64) -> bool { true }
}

/// Opaque handle to a Maelstrom runtime + CLI session.
pub struct MaelstromHandle {
    runner: PlatformRuntimeRunner,
    session: CliSessionExecutor,
}

/// Creates a new offline/mocked `MaelstromHandle` for host integration.
#[no_mangle]
pub extern "C" fn maelstrom_create_offline() -> *mut MaelstromHandle {
    let wt = Arc::new(MockWindowTracker::new());
    let cap = Arc::new(MockScreenCapturer::new());
    let act = Arc::new(FailSafeInputActuator::new_with_backend(
        Arc::new(FfiNoopBackend),
        SafeActuatorConfig::default(),
    ));
    let runner = PlatformRuntimeRunner::new(
        PlatformRunnerConfig::default(),
        wt,
        cap,
        act,
        AutonomousEngineConfig::default(),
        CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
        NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720)),
        OperatingMode::Normal,
        1,
    );
    Box::into_raw(Box::new(MaelstromHandle {
        runner,
        session: CliSessionExecutor::new(),
    }))
}

/// Executes a single CLI command line against the handle. Caller must free returned string with `maelstrom_free_string`.
///
/// # Safety
/// `handle` must be a valid pointer from `maelstrom_create_offline`, and `cmd` must be a valid null-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_execute_cli(
    handle: *mut MaelstromHandle,
    cmd: *const c_char,
    now_ms: f64,
) -> *mut c_char {
    if handle.is_null() || cmd.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let Ok(line) = CStr::from_ptr(cmd).to_str() else {
        return std::ptr::null_mut();
    };
    let out = match h.session.execute_line(&mut h.runner, line, now_ms) {
        Ok(rep) => rep.output_text,
        Err(e) => format!("Error: {}", e),
    };
    CString::new(out)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Advances the runtime by one tick and returns `1` if actuator latches are clean, `0` otherwise.
///
/// # Safety
/// `handle` must be a valid pointer from `maelstrom_create_offline`.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_tick_and_is_clean(
    handle: *mut MaelstromHandle,
    now_ms: f64,
) -> i32 {
    if handle.is_null() {
        return 0;
    }
    let h = &mut *handle;
    let rep = h.runner.tick(now_ms, None, &[], None, None, None, None, false, true);
    if rep.is_clean { 1 } else { 0 }
}

/// Frees a C string allocated by `maelstrom_execute_cli`.
///
/// # Safety
/// `ptr` must be null or a pointer returned by `maelstrom_execute_cli`.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

/// Destroys a `MaelstromHandle`.
///
/// # Safety
/// `handle` must be null or a valid pointer from `maelstrom_create_offline`.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_destroy(handle: *mut MaelstromHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ffi_lifecycle_and_cli_execution() {
        unsafe {
            let h = maelstrom_create_offline();
            assert!(!h.is_null());

            let cmd = CString::new("status").unwrap();
            let res_ptr = maelstrom_execute_cli(h, cmd.as_ptr(), 100.0);
            assert!(!res_ptr.is_null());
            let res_str = CStr::from_ptr(res_ptr).to_str().unwrap();
            assert!(res_str.contains("Clean=true"));

            maelstrom_free_string(res_ptr);
            maelstrom_destroy(h);
        }
    }
}
