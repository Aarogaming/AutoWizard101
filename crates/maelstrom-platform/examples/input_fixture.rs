//! `input_fixture`: a disposable window that records the input it receives, for live tests of
//! the host's dispatch gates (PIPELINE P-14) without a game.
//!
//! It only receives input and sends none, so it uses no input, lease or capture type
//! (`cargo xtask verify-glassbox`). Run it, pin a scratch pack to this executable's SHA-256,
//! and point the host at the HWND it prints. Every key, mouse button and mouse move that
//! reaches the window is appended to the log as one JSON line. The test then reads the log to
//! see whether a dispatch arrived ("received one press and release") or was refused
//! ("received nothing").
//!
//! Usage: `input_fixture <log.jsonl> [timeout_s]`. It closes itself after `timeout_s`
//! (default 300, at most 3600) so a forgotten fixture never lingers.

#[cfg(windows)]
mod fixture {
    use std::fs::File;
    use std::io::Write;
    use std::sync::Mutex;

    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{GetStockObject, HBRUSH, WHITE_BRUSH};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer, PostQuitMessage,
        RegisterClassW, SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage, CW_USEDEFAULT,
        MSG, SW_SHOW, WINDOW_EX_STYLE, WM_CHAR, WM_DESTROY, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
        WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
        WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };

    /// The log the window procedure appends to; set once before the window exists.
    static LOG: Mutex<Option<File>> = Mutex::new(None);
    /// Monotonic event number, so the log shows order even when lines share a millisecond.
    static SEQ: Mutex<u64> = Mutex::new(0);

    fn record(kind: &str, a: usize, b: isize) {
        let mut seq = SEQ.lock().unwrap_or_else(|p| p.into_inner());
        *seq += 1;
        if let Some(f) = LOG.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            let _ = writeln!(
                f,
                r#"{{"seq":{},"event":"{kind}","wparam":{a},"lparam":{b}}}"#,
                *seq
            );
            let _ = f.flush();
        }
    }

    extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let name = match msg {
            WM_KEYDOWN => Some("key_down"),
            WM_KEYUP => Some("key_up"),
            WM_SYSKEYDOWN => Some("sys_key_down"),
            WM_SYSKEYUP => Some("sys_key_up"),
            WM_CHAR => Some("char"),
            WM_MOUSEMOVE => Some("mouse_move"),
            WM_LBUTTONDOWN => Some("left_down"),
            WM_LBUTTONUP => Some("left_up"),
            WM_RBUTTONDOWN => Some("right_down"),
            WM_RBUTTONUP => Some("right_up"),
            _ => None,
        };
        if let Some(n) = name {
            record(n, wparam.0, lparam.0);
        }
        match msg {
            WM_TIMER => {
                record("timeout", 0, 0);
                // SAFETY: hwnd is this window, owned by this thread; timer 1 was set below.
                unsafe {
                    let _ = KillTimer(Some(hwnd), 1);
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                record("closed", 0, 0);
                // SAFETY: called on the window's own thread to end its message loop.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: default handling for a message this procedure does not consume.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub fn run(log_path: &str, timeout_s: u32) -> Result<(), String> {
        let file = File::create(log_path).map_err(|e| format!("create {log_path}: {e}"))?;
        *LOG.lock().unwrap_or_else(|p| p.into_inner()) = Some(file);
        // SAFETY: plain Win32 window creation and message loop on this thread. The class and
        // window live for the process; every handle passed back in comes from these calls.
        unsafe {
            let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            let class = w!("MaelstromInputFixture");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                lpszClassName: class,
                hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err("RegisterClassW failed".into());
            }
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("maelstrom-input-fixture"),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                480,
                240,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .map_err(|e| e.to_string())?;
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            SetTimer(Some(hwnd), 1, timeout_s.saturating_mul(1000), None);
            println!(
                r#"{{"pid":{},"hwnd":{},"log":{:?}}}"#,
                std::process::id(),
                hwnd.0 as usize,
                log_path
            );
            let _ = std::io::stdout().flush();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(log) = args.get(1) else {
        eprintln!("usage: input_fixture <log.jsonl> [timeout_s]");
        std::process::exit(2);
    };
    // Bounded lifetime: default 300 s, never more than an hour.
    let timeout_s = args
        .get(2)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(300)
        .clamp(1, 3600);
    #[cfg(windows)]
    if let Err(e) = fixture::run(log, timeout_s) {
        eprintln!("input_fixture: {e}");
        std::process::exit(1);
    }
    #[cfg(not(windows))]
    {
        let _ = (log, timeout_s);
        eprintln!("input_fixture needs Windows");
        std::process::exit(1);
    }
}
