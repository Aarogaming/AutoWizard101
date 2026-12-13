//! `maelstrom-tray-supervisor`: taskbar tray supervisor for the resident Rust host.
//!
//! Bootstrap-only: owns one Win32 message-only window, one tray icon, and one child host process.
//! It never opens W101, captures frames, dispatches input, or starts a second scheduler. The host is
//! launched in Observe mode with a stop file; every decision comes from the pure state machine in
//! `tests/support/tray_supervisor.rs`, which is included by path because `lib.rs` is owned by
//! another lane.

#[path = "../../tests/support/tray_supervisor.rs"]
mod tray_supervisor;

use maelstrom_platform::tray_host::{TrayHostController, TrayStatus};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tray_supervisor::{tray_supervisor_step, TrayHostSpec, TrayHostStatus, TraySupervisorAction};

fn usage() -> String {
    String::from(
        "usage: maelstrom-tray-supervisor --data-root DIR --host-exe PATH --games-dir DIR \
--stop-file PATH [--max-restarts N] [--poll-ms N]",
    )
}

fn parse_args() -> Result<TrayHostSpec, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_root: Option<PathBuf> = None;
    let mut host_exe: Option<PathBuf> = None;
    let mut games_dir: Option<PathBuf> = None;
    let mut stop_file: Option<PathBuf> = None;
    let mut max_restarts = 2u32;
    let mut poll_ms = 250u64;
    let mut index = 0usize;
    while index < args.len() {
        let key = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("{key} needs a value"))?;
        match key {
            "--data-root" => data_root = Some(PathBuf::from(value)),
            "--host-exe" => host_exe = Some(PathBuf::from(value)),
            "--games-dir" => games_dir = Some(PathBuf::from(value)),
            "--stop-file" => stop_file = Some(PathBuf::from(value)),
            "--max-restarts" => {
                max_restarts = value
                    .parse::<u32>()
                    .map_err(|e| format!("invalid --max-restarts: {e}"))?;
            }
            "--poll-ms" => {
                poll_ms = value
                    .parse::<u64>()
                    .map_err(|e| format!("invalid --poll-ms: {e}"))?;
            }
            _ => return Err(format!("unexpected argument '{key}'")),
        }
        index += 2;
    }
    let data_root = data_root.ok_or_else(|| String::from("--data-root is required"))?;
    let host_exe = host_exe.ok_or_else(|| String::from("--host-exe is required"))?;
    let games_dir = games_dir.ok_or_else(|| String::from("--games-dir is required"))?;
    let mut stop_path =
        PathBuf::from(stop_file.ok_or_else(|| String::from("--stop-file is required"))?);
    if !stop_path.is_absolute() {
        stop_path = data_root.join(stop_path);
    }
    let spec = TrayHostSpec {
        host_exe,
        data_root,
        games_dir,
        stop_file: stop_path,
        max_restarts,
        poll_ms,
    };
    spec.validate()?;
    if !spec.host_exe.is_file() {
        return Err(String::from("host-exe does not exist"));
    }
    Ok(spec)
}

fn tray_status(status: TrayHostStatus) -> TrayStatus {
    match status {
        TrayHostStatus::Starting | TrayHostStatus::Running | TrayHostStatus::Restarting(_) => {
            TrayStatus::Observing
        }
        TrayHostStatus::StopRequested | TrayHostStatus::Exhausted => TrayStatus::Stopped,
    }
}

fn spawn_host(spec: &TrayHostSpec) -> Result<Child, String> {
    Command::new(&spec.host_exe)
        .args(spec.host_args())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn host '{}': {e}", spec.host_exe.display()))
}

fn child_running(child: &mut Option<Child>) -> bool {
    match child.as_mut() {
        Some(child) => matches!(child.try_wait(), Ok(None)),
        None => false,
    }
}

fn terminate_child(child: &mut Option<Child>) {
    if let Some(mut child) = child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(windows)]
fn run(spec: &TrayHostSpec) -> Result<(), String> {
    use windows::core::w;
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, PostQuitMessage,
            RegisterClassW, TranslateMessage, HWND_MESSAGE, MSG, PM_REMOVE, WINDOW_EX_STYLE,
            WINDOW_STYLE, WM_DESTROY, WM_QUIT, WNDCLASSW,
        },
    };

    // SAFETY: This window procedure only forwards Windows-supplied messages. It owns no heap state
    // and no actuation path; `PostQuitMessage` is the sole intentional control action.
    unsafe extern "system" fn proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        // SAFETY: `hwnd`, `message` and both parameters are valid for the lifetime of this window.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    // SAFETY: The class name is static and all window creation, dispatch and destruction happen on
    // this single bootstrap thread. No cross-thread window access occurs.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let class = w!("MaelstromTraySupervisor");
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Maelstrom supervisor"),
            WINDOW_STYLE(0),
            0,
            0,
            1,
            1,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?
    };

    let mut tray = TrayHostController::default();
    let mut status = TrayHostStatus::Starting;
    let mut child: Option<Child> = None;
    let result = loop {
        let stop_present = spec.stop_file.exists();
        let running = child_running(&mut child);
        if !running && child.is_some() {
            terminate_child(&mut child);
        }
        let (next, action) = tray_supervisor_step(status, stop_present, running, spec.max_restarts);
        status = next;
        if let Err(err) = tray.sync_hwnd(hwnd.0 as u64, tray_status(status)) {
            eprintln!("tray status error: {err}");
        }
        match action {
            TraySupervisorAction::SpawnHost => {
                if child.is_none() {
                    match spawn_host(spec) {
                        Ok(new_child) => child = Some(new_child),
                        Err(err) => {
                            eprintln!("host spawn error: {err}");
                            status = TrayHostStatus::Exhausted;
                        }
                    }
                }
            }
            TraySupervisorAction::TerminateHost | TraySupervisorAction::Quit => break Ok(()),
            TraySupervisorAction::Continue => {}
        }

        // SAFETY: `MSG` is zero-initialised and owned by this thread; PM_REMOVE with no filter is
        // valid for the window's message queue. Dispatch only runs this module's window procedure.
        unsafe {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    break;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(spec.poll_ms));
    };
    terminate_child(&mut child);
    tray.clear();
    result
}

fn main() {
    let spec = match parse_args() {
        Ok(spec) => spec,
        Err(err) => {
            eprintln!("ERROR: {err}\n{}", usage());
            std::process::exit(2);
        }
    };
    #[cfg(windows)]
    if let Err(err) = run(&spec) {
        eprintln!("ERROR: {err}");
        std::process::exit(1);
    }
    #[cfg(not(windows))]
    {
        let _ = spec;
        eprintln!("ERROR: tray supervisor is Windows-only");
        std::process::exit(2);
    }
}
