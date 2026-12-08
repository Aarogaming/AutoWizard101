//! One observed menu hop: long-exposure the window, OCR it with word boxes, find `--label`,
//! click its center through Maelstrom's lease-guarded actuator, then observe again and report
//! what changed. Without `--live` it stops before input (dry run).
//!
//! Safety: holds the per-user input lease for the whole hop, sends exactly one click (window
//! messages to the target HWND, client coordinates), never retries, and writes a trace
//! (`--trace <file>`) with before/after labels so the hop can be replayed and learned from.
//!
//! Usage: `menu_hop --hwnd <HWND> --label Play [--stack Play,Settings,Marketplace] [--live] [--trace out.json] [--frames 8]`

use maelstrom_core::capability_token::InputLeaseToken;
use maelstrom_core::InputEvent;
use maelstrom_platform::ocr_words::{
    label_center, recognize_lines, recognize_lines_tiled, OcrLine,
};
use maelstrom_platform::safe_input_actuator::{FailSafeInputActuator, SafeActuatorConfig};
use maelstrom_platform::user_input_lease::UserInputLease;
use maelstrom_platform::visual_invariant::{invariant_mask, long_exposure};
use maelstrom_platform::wgc_capture::WgcWindowCapturer;
use serde_json::json;
use std::{env, error::Error, fs, path::PathBuf, thread, time::Duration, time::Instant};

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Long-exposure frame, its width and height, and the burst's changed share (per mille).
type Exposure = (Vec<u8>, u32, u32, u16);

/// Captures `n` frames 250 ms apart and returns their long exposure.
fn observe(cap: &WgcWindowCapturer, n: usize) -> Result<Exposure, Box<dyn Error>> {
    let mut frames = Vec::new();
    let (mut w, mut h) = (0, 0);
    for i in 0..n {
        if i > 0 {
            thread::sleep(Duration::from_millis(250));
        }
        let f = cap
            .grab_frame_with_timeout(2000)?
            .0
            .ok_or("no fresh frame")?;
        (w, h) = (f.width, f.height);
        frames.push(f.bgra);
    }
    let refs: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
    let mask = invariant_mask(&refs, w, h)?;
    Ok((long_exposure(&refs, w, h)?, w, h, mask.changed_permille))
}

/// Offset of the client area's origin inside the captured window frame.
#[cfg(windows)]
fn client_offset(hwnd: u64, frame_w: u32, frame_h: u32) -> Result<(i32, i32, i32, i32), String> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    let mut rc = RECT::default();
    // SAFETY: `rc` is a valid out-pointer; an invalid HWND only makes the call fail.
    unsafe { GetClientRect(HWND(hwnd as usize as _), &mut rc) }
        .map_err(|e| format!("GetClientRect: {e}"))?;
    let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);
    // WGC captures the visible frame: equal side borders, title bar on top, bottom border = side.
    let side = (frame_w as i32 - cw) / 2;
    let top = frame_h as i32 - ch - side;
    if side < 0 || top < 0 {
        return Err(format!(
            "client {cw}x{ch} larger than frame {frame_w}x{frame_h}"
        ));
    }
    Ok((side, top, cw, ch))
}

/// Reads the whole frame (tiled OCR) plus every light control face separately. Light buttons
/// carry thin gray text that whole-frame OCR misses; inside a face, darkening everything that is
/// not white (the Settings-qualification preprocessing) makes the label high-contrast. A face
/// label is reported with the face's bounds, so its center is the button's center.
fn read_screen(bgra: &[u8], w: u32, h: u32) -> Result<Vec<OcrLine>, Box<dyn Error>> {
    let mut lines = recognize_lines_tiled(bgra, w, h)?;
    let faces = maelstrom_reflex::menu_controls::light_control_faces(bgra, w as usize, h as usize)?;
    for f in faces {
        let (fw, fh) = (f.right - f.left, f.bottom - f.top);
        let (dx, dy) = (fw / 24, fh / 8);
        let (cw, ch) = (fw - 2 * dx, fh - 2 * dy);
        let mut crop = Vec::with_capacity(cw * ch * 4);
        for y in f.top + dy..f.bottom - dy {
            for x in f.left + dx..f.right - dx {
                let i = 4 * (y * w as usize + x);
                let ink = 255 - bgra[i..i + 3].iter().min().copied().unwrap_or(255);
                let level = 255 - ink.saturating_sub(6).saturating_mul(7);
                crop.extend_from_slice(&[level, level, level, 255]);
            }
        }
        // Tight-crop to the ink: WinRT OCR drops a short word floating in a wide blank face.
        let (mut l, mut t, mut r, mut b) = (cw, ch, 0, 0);
        for y in 0..ch {
            for x in 0..cw {
                if crop[4 * (y * cw + x)] < 128 {
                    (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
                }
            }
        }
        if r <= l || b <= t {
            continue;
        }
        let (iw, ih) = (r - l, b - t);
        let mut ink = Vec::with_capacity(iw * ih * 4);
        for y in t..b {
            ink.extend_from_slice(&crop[4 * (y * cw + l)..4 * (y * cw + r)]);
        }
        // Several scales; keep the first non-empty read.
        let mut text = String::new();
        let mut buf = Vec::new();
        let (mut ow, mut oh) = (0, 0);
        for scale in [2, 3, 4] {
            (buf, ow, oh) = maelstrom_platform::winrt_ocr::pad_and_scale_bgra_for_ocr(
                &ink, iw as u32, ih as u32, 16, scale,
            )?;
            text = recognize_lines(&buf, ow, oh)?
                .iter()
                .map(|l| l.text.clone())
                .collect::<Vec<_>>()
                .join(" ");
            if !text.is_empty() {
                break;
            }
        }
        if env::var_os("MENU_HOP_DEBUG").is_some() {
            eprintln!("face {:?} -> {text:?}", [f.left, f.top, f.right, f.bottom]);
            let _ = fs::write(format!("face_{}_{}.bgra", f.left, f.top), &buf);
            eprintln!("  crop {ow}x{oh}");
        }
        // Unread faces are kept with empty text so layout inference can name them.
        let bounds = [f.left as u32, f.top as u32, f.right as u32, f.bottom as u32];
        if !text.is_empty() {
            lines.retain(|l| !(l.text.eq_ignore_ascii_case(&text)));
        }
        lines.push(OcrLine {
            text,
            bounds,
            words: vec![],
        });
    }
    Ok(lines)
}

/// Names an unread button by elimination from a known vertical stack (`--stack A,B,C`): if the
/// label's stack neighbour was read, and exactly one unread face of the same width sits directly
/// above or below it (within one face height), that face is the label. Anything less certain
/// returns `None`; the click that follows must still be verified by a screen change.
fn infer_from_stack(lines: &[OcrLine], label: &str, stack: &[String]) -> Option<[u32; 2]> {
    let idx = stack.iter().position(|s| s.eq_ignore_ascii_case(label))?;
    for (dir, n) in [(1i32, idx + 1), (-1, idx.wrapping_sub(1))] {
        let Some(neighbour) = stack.get(n) else {
            continue;
        };
        let Some(anchor) = lines
            .iter()
            .find(|l| l.text.eq_ignore_ascii_case(neighbour))
        else {
            continue;
        };
        let [al, at, ar, ab] = anchor.bounds;
        let height = ab - at;
        let hits: Vec<&OcrLine> = lines
            .iter()
            .filter(|l| l.text.is_empty())
            .filter(|l| {
                let [l0, t0, r0, b0] = l.bounds;
                let aligned = l0.abs_diff(al) <= 6 && r0.abs_diff(ar) <= 6;
                let adjacent = if dir == 1 {
                    b0 <= at && at - b0 <= height
                } else {
                    t0 >= ab && t0 - ab <= height
                };
                aligned && adjacent && (b0 - t0).abs_diff(height) <= 6
            })
            .collect();
        if let [only] = hits.as_slice() {
            let [l, t, r, b] = only.bounds;
            return Some([l + (r - l) / 2, t + (b - t) / 2]);
        }
    }
    None
}

/// One real left click at client `(x, y)` through `SendInput`, for games that ignore posted
/// window messages (Minecraft Bedrock). Brings the target to the foreground and refuses to click
/// unless it actually is foreground afterwards; restores the user's cursor position after.
#[cfg(windows)]
fn os_click(hwnd: u64, x: i32, y: i32) -> Result<(), String> {
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEINPUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId,
        SetCursorPos, SetForegroundWindow,
    };
    let target = HWND(hwnd as usize as _);
    let mut pt = POINT { x, y };
    let mut saved = POINT::default();
    // SAFETY: valid out-pointers; calls on an invalid HWND fail without side effects. Focus is
    // requested while briefly attached to the current foreground thread's input queue (Windows
    // refuses focus changes from background processes otherwise), then detached.
    unsafe {
        let _ = GetCursorPos(&mut saved);
        if !ClientToScreen(target, &mut pt).as_bool() {
            return Err("ClientToScreen failed".into());
        }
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
    // SAFETY: read-only query.
    if unsafe { GetForegroundWindow() } != target {
        return Err("target did not become foreground; no click sent".into());
    }
    let mouse = |flags, dx: i32, dy: i32| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let button = |flags| mouse(flags, 0, 0);
    // SAFETY: cursor move to an on-screen point, hover with small relative moves (games often
    // update hover only on motion events), then one down/up pair while still hovering, with
    // exact INPUT stride. The hover lit Play green but a 250 ms settle did not activate it.
    unsafe {
        SetCursorPos(pt.x, pt.y).map_err(|e| format!("SetCursorPos: {e}"))?;
        for (dx, dy) in [(2, 0), (-2, 1), (0, -1)] {
            thread::sleep(Duration::from_millis(200));
            let _ = SendInput(
                &[mouse(MOUSEEVENTF_MOVE, dx, dy)],
                std::mem::size_of::<INPUT>() as i32,
            );
        }
        thread::sleep(Duration::from_millis(200));
        let down = [button(MOUSEEVENTF_LEFTDOWN)];
        if SendInput(&down, std::mem::size_of::<INPUT>() as i32) != 1 {
            return Err("SendInput down failed".into());
        }
        thread::sleep(Duration::from_millis(120));
        let up = [button(MOUSEEVENTF_LEFTUP)];
        let sent_up = SendInput(&up, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(300));
        let _ = SetCursorPos(saved.x, saved.y);
        if sent_up != 1 {
            return Err("SendInput up failed".into());
        }
    }
    Ok(())
}

fn labels(lines: &[OcrLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|l| !l.text.is_empty())
        .map(|l| l.text.clone())
        .collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let hwnd: u64 = flag(&args, "--hwnd").ok_or("--hwnd")?.parse()?;
    let label = flag(&args, "--label").ok_or("--label")?;
    let n: usize = flag(&args, "--frames").map_or(Ok(8), |v| v.parse())?;
    let live = args.iter().any(|a| a == "--live");
    // Per-monitor DPI awareness: client coordinates must be physical pixels like the WGC frame,
    // or a 125% display shrinks the client rect and every click lands short.
    #[cfg(windows)]
    // SAFETY: process-wide setting made once at startup, before any window call.
    unsafe {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let cap = WgcWindowCapturer::open_hwnd(hwnd)?;
    let t0 = Instant::now();
    let (before, w, h, changed_before) = observe(&cap, n)?;
    let lines_before = read_screen(&before, w, h)?;
    let stack: Vec<String> = flag(&args, "--stack")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
        .unwrap_or_default();
    let (target, provenance) = match label_center(&lines_before, &label) {
        Ok(c) => (Ok(c), "ocr"),
        Err(e) => match infer_from_stack(&lines_before, &label, &stack) {
            Some(c) => (Ok(c), "layout-inferred"),
            None => (Err(e), "none"),
        },
    };
    let (side, top, cw, ch) = client_offset(hwnd, w, h)?;
    let mut trace = json!({
        "hwnd": hwnd, "label": label, "live": live, "frame": [w, h],
        "client_offset": [side, top], "client_size": [cw, ch],
        "changed_permille_before": changed_before,
        "labels_before": labels(&lines_before),
        "target_provenance": provenance,
        "observe_ms": t0.elapsed().as_millis() as u64,
    });
    let result = (|| -> Result<serde_json::Value, Box<dyn Error>> {
        let [fx, fy] = target.map_err(|e| e.to_string())?;
        let (x, y) = (fx as i32 - side, fy as i32 - top);
        if x < 0 || y < 0 || x >= cw || y >= ch {
            return Err(format!("target ({x},{y}) outside client {cw}x{ch}").into());
        }
        if !live {
            return Ok(json!({"dry_run": true, "click_client": [x, y]}));
        }
        let local = PathBuf::from(env::var("LOCALAPPDATA")?);
        let data_dir = local.join("Maelstrom").join("session-locks");
        let _lease = UserInputLease::acquire("claude-menu-hop", &local, &data_dir)?;
        let token = InputLeaseToken::acquire(1, "claude-menu-hop", 0, 10_000);
        let os_input = args.iter().any(|a| a == "--os-input");
        let t_click = Instant::now();
        if os_input {
            if !token.is_valid(1) {
                return Err("input lease token invalid".into());
            }
            os_click(hwnd, x, y)?;
        } else {
            let actuator = FailSafeInputActuator::new_native(SafeActuatorConfig::default());
            let click = InputEvent::MouseClick { x, y, button: 1 };
            actuator.dispatch_with_lease(hwnd, &click, &token, 1)?;
        }
        let dispatch_us = t_click.elapsed().as_micros() as u64;
        thread::sleep(Duration::from_millis(1500));
        let (after, aw, ah, changed_after) = observe(&cap, n)?;
        let lines_after = read_screen(&after, aw, ah)?;
        // Success needs positive evidence of the next screen: every `--expect` label read, and
        // every `--gone` label (read before the click) no longer read. Label-set overlap alone
        // was fooled by OCR noise on an unchanged screen (hop2, 2026-12-07).
        let b = labels(&lines_after);
        let list = |name: &str| -> Vec<String> {
            flag(&args, name)
                .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
                .unwrap_or_default()
        };
        let seen = |l: &str| b.iter().any(|x| x.eq_ignore_ascii_case(l));
        let expect_ok = list("--expect").iter().all(|l| seen(l));
        let gone_ok = list("--gone").iter().all(|l| !seen(l));
        let verified =
            (!list("--expect").is_empty() || !list("--gone").is_empty()) && expect_ok && gone_ok;
        Ok(json!({
            "click_client": [x, y], "dispatch_us": dispatch_us,
            "input_path": if os_input { "sendinput-foreground" } else { "postmessage-actuator" },
            "changed_permille_after": changed_after,
            "labels_after": b,
            "expect_ok": expect_ok,
            "gone_ok": gone_ok,
            "hop_verified": verified,
        }))
    })();
    match result {
        Ok(v) => trace["outcome"] = v,
        Err(e) => trace["error"] = json!(e.to_string()),
    }
    if let Some(out) = flag(&args, "--trace") {
        fs::write(&out, serde_json::to_string_pretty(&trace)?)?;
    }
    println!("{}", serde_json::to_string_pretty(&trace)?);
    Ok(())
}
