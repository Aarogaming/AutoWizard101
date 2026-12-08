//! Keyboard-path probe: which `SendInput` keyboard encoding does a foreground game act on?
//!
//! Why: Stage 1 of `docs/MINECRAFT_TRAINING_PLAN.md` (runs 4-7, 2026-12-08) showed Bedrock
//! ignoring the host's keys (scan-code-only, tagged `dwExtraInfo`): a 1,001 ms `W` left the
//! frame pixel-identical and Escape never closed the pause menu, while an untagged `SendInput`
//! mouse click did press Resume. This probe presses one hotbar key per encoding and measures
//! whether the hotbar selection moved, so the host's backend is fixed on evidence.
//!
//! Encodings (each presses a different hotbar key, so each reach is visible on its own):
//! `scan` = `KEYEVENTF_SCANCODE`, `wVk` 0, untagged, key `1`; `scan-tagged` = the host's exact
//! encoding (`dwExtraInfo` = `--tag`, default the host's `MAELSTROM_LL_EXEMPT_TAG`), key `2`; `vk` = `wVk` + `wScan` without
//! `KEYEVENTF_SCANCODE`, untagged, key `4`. Hotbar keys are used because their effect (the
//! selection frame moving) does not depend on terrain the way walking does.
//!
//! Safety: holds the per-user input lease for the whole probe, so no second controller can
//! act; sends nothing unless the target is foreground; each press is a bounded 150 ms hold
//! always followed by the key-up; a physical Escape aborts the rest. Without `--live` it only
//! reports what it would send.
//!
//! Usage: `key_probe --hwnd <HWND> [--tag <n>] [--live]`

use maelstrom_platform::safe_input_actuator::vk_to_scancode;
use maelstrom_platform::user_input_lease::UserInputLease;
use maelstrom_platform::wgc_capture::WgcWindowCapturer;
use serde_json::json;
use std::{env, error::Error, path::PathBuf, thread, time::Duration};

/// Press length: several frames at any realistic frame rate, far below the plan's 2 s limit.
const HOLD_MS: u64 = 150;
/// (encoding, hotbar VK) pairs; slot 3 was selected when this was written, so none is a no-op.
const MODES: &[(&str, u16)] = &[("scan", 0x31), ("scan-tagged", 0x32), ("vk", 0x34)];

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Mean absolute grey difference over the hotbar band (bottom 9%, middle third of the width),
/// where the selection frame is drawn at every GUI scale.
fn hotbar_diff(a: &[u8], b: &[u8], w: u32, h: u32) -> f64 {
    let (mut s, mut n) = (0u64, 0u64);
    for y in h * 91 / 100..h {
        for x in w / 3..w * 2 / 3 {
            let i = ((y * w + x) * 4) as usize;
            let ga = (u32::from(a[i]) + u32::from(a[i + 1]) * 2 + u32::from(a[i + 2])) / 4;
            let gb = (u32::from(b[i]) + u32::from(b[i + 1]) * 2 + u32::from(b[i + 2])) / 4;
            s += u64::from(ga.abs_diff(gb));
            n += 1;
        }
    }
    s as f64 / n.max(1) as f64
}

#[cfg(windows)]
fn send_key(vk: u16, scan: u16, mode: &str, tag: usize, up: bool) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        KEYEVENTF_SCANCODE, VIRTUAL_KEY,
    };
    let mut flags = if mode == "vk" {
        0
    } else {
        KEYEVENTF_SCANCODE.0
    };
    if up {
        flags |= KEYEVENTF_KEYUP.0;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(if mode == "vk" { vk } else { 0 }),
                wScan: scan,
                dwFlags: KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: if mode == "scan-tagged" { tag } else { 0 },
            },
        },
    };
    // SAFETY: one INPUT with its exact stride; the caller has verified foreground and holds the
    // user input lease. A rejected event is reported, never retried.
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent == 1 {
        Ok(())
    } else {
        Err("SendInput rejected the key event".into())
    }
}

/// Brings the target forward (attached to the foreground thread's input queue, which Windows
/// requires of a background process) and reports whether it is foreground afterwards.
#[cfg(windows)]
fn bring_forward(hwnd: u64) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    let target = HWND(hwnd as usize as _);
    // SAFETY: plain focus calls; an invalid handle fails harmlessly; detached right after.
    unsafe {
        let fg = GetForegroundWindow();
        if fg != target {
            let fg_thread = GetWindowThreadProcessId(fg, None);
            let me = GetCurrentThreadId();
            let attached = fg_thread != 0 && AttachThreadInput(me, fg_thread, true).as_bool();
            let _ = BringWindowToTop(target);
            let _ = SetForegroundWindow(target);
            if attached {
                let _ = AttachThreadInput(me, fg_thread, false);
            }
        }
    }
    thread::sleep(Duration::from_millis(300));
    is_foreground(hwnd)
}

#[cfg(windows)]
fn is_foreground(hwnd: u64) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: read-only query.
    unsafe { GetForegroundWindow().0 as usize as u64 == hwnd }
}

/// Physical Escape is the owner's hard stop here too.
#[cfg(windows)]
fn escape_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // SAFETY: stateless read-only key-state query; bit 15 = held.
    (unsafe { GetAsyncKeyState(0x1B) } as u16 & 0x8000) != 0
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let hwnd: u64 = flag(&args, "--hwnd").ok_or("--hwnd")?.parse()?;
    let tag: usize = flag(&args, "--tag")
        .map(|t| t.parse())
        .transpose()?
        .unwrap_or(maelstrom_platform::ll_input_hooks::MAELSTROM_LL_EXEMPT_TAG);
    if !args.iter().any(|a| a == "--live") {
        println!(
            "{}",
            json!({"dry_run": true, "modes": MODES, "hold_ms": HOLD_MS})
        );
        return Ok(());
    }
    let local = PathBuf::from(env::var("LOCALAPPDATA")?);
    let _lease = UserInputLease::acquire(
        "claude-key-probe",
        &local,
        &local.join("Maelstrom").join("session-locks"),
    )?;
    let cap = WgcWindowCapturer::open_hwnd(hwnd)?;
    let grab = || -> Result<(Vec<u8>, u32, u32), Box<dyn Error>> {
        let f = cap
            .grab_fresh_frame_with_timeout(2000)?
            .0
            .ok_or("no fresh frame")?;
        Ok((f.bgra, f.width, f.height))
    };
    let mut results = Vec::new();
    for &(mode, vk) in MODES {
        if escape_down() {
            results.push(json!({"mode": mode, "skipped": "owner-escape"}));
            break;
        }
        if !bring_forward(hwnd) {
            results.push(json!({"mode": mode, "skipped": "not-foreground"}));
            break;
        }
        let scan = vk_to_scancode(u32::from(vk))
            .ok_or("no scan code for that VK")?
            .scancode;
        // Idle control: the same interval with no input.
        let (a, w, h) = grab()?;
        thread::sleep(Duration::from_millis(HOLD_MS + 300));
        let (b, ..) = grab()?;
        send_key(vk, scan, mode, tag, false)?;
        thread::sleep(Duration::from_millis(HOLD_MS));
        let up = send_key(vk, scan, mode, tag, true);
        thread::sleep(Duration::from_millis(300));
        let (c, ..) = grab()?;
        up?;
        let (idle, acted) = (hotbar_diff(&a, &b, w, h), hotbar_diff(&b, &c, w, h));
        results.push(
            json!({"mode": mode, "vk": vk, "idle_diff": idle, "acted_diff": acted,
            "reached": acted > (3.0 * idle).max(0.5)}),
        );
        thread::sleep(Duration::from_millis(500));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"hwnd": hwnd, "hold_ms": HOLD_MS, "results": results})
        )?
    );
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("key_probe needs Windows");
}
