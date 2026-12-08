//! Minecraft live trainer for `docs/MINECRAFT_TRAINING_PLAN.md` (owner-approved 2026-12-08).
//!
//! Status: `--stage 1` here is the walk-forward trial, which the plan (revised 2026-12-08 after
//! the player walked off a ledge) now runs as Stage 2, after mouse look, with Sneak held and a
//! drop-ahead look before each step. Do not run it live until the look stage and the drop-ahead
//! check exist; frames are now fresh (`grab_fresh_frame_with_timeout`).
//!
//! Drives one stage at a time against the resident `--serve-pipe --with-ll-hooks` host, which is
//! the single input owner: this process never sends game input itself. It only observes (its own
//! WGC capture), asks the host to act (`lease-acquire`, `actuate-manifest-action`,
//! `lease-release`, `cleanup-verify`), grades each trial from before/after frames, and appends a
//! receipt line per trial. A stage graduates on 3 consecutive passes and stalls after 5
//! consecutive failures (the plan's rules); a dirty cleanup or a host hard-stop ends the run.
//!
//! Usage: `mc_train --hwnd <HWND> --stage 1 --out <dir> [--runner <maelstrom-runner.exe>]
//!         [--hold-ms 75] [--games-dir games]`. Sessions start only after the
//! owner has been idle 3 s (Bedrock takes input only while focused); owner input ends the
//! session, an Escape hard stop ends training.
//!        `mc_train --grade-zoom <before.gray> <after.gray> <W> <H>` (offline grader check)

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_platform::adapter_sensors::{
    detect_phase_references, evaluate_manifest_sensors, SensorFactValue,
};
use maelstrom_platform::hud_scale::resolve_hud_rois;
use maelstrom_platform::wgc_capture::WgcWindowCapturer;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::{env, error::Error, fs, path::PathBuf, thread, time::Duration, time::Instant};

/// Grey working images are the frame downscaled by this factor (2560 -> 320 wide): enough detail
/// for a 1% zoom to move edge pixels by about 1.6 px, small enough to search quickly.
const GRAY_DOWNSCALE: u32 = 8;
/// Zoom factors tried; above 1 means the scene expanded (moved forward).
const ZOOMS: &[f64] = &[
    0.97, 0.98, 0.99, 0.995, 1.0, 1.005, 1.01, 1.015, 1.02, 1.03, 1.04, 1.06,
];
/// Shift search (grey pixels) absorbing view bobbing and tiny look drift.
const SHIFT: i32 = 3;
/// A zoom only counts when it beats the best unzoomed alignment by this share of its error.
const MIN_ZOOM_GAIN: f64 = 0.08;
/// Consecutive passes that graduate a stage, consecutive failures that stall it (plan section 2).
const GRADUATE_AFTER: u32 = 3;
const STALL_AFTER: u32 = 5;
/// Escape hold for screen recovery. Run 4 (2026-12-08) sent ten 0 ms taps and the pause menu
/// never closed: Bedrock samples key state per frame, so a tap shorter than a frame can be lost.
/// 80 ms spans several frames even at 30 fps.
const ESC_HOLD_MS: u64 = 80;

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// One request per connection, 4-byte LE length framing (the host's `JobDeckWire`).
fn pipe_call(pipe: &str, req: &Value) -> Result<Value, Box<dyn Error>> {
    let path = format!(r"\\.\pipe\{pipe}");
    // The host re-creates its pipe instance between requests; "busy" (231) or "not found" (2)
    // right after a previous call or at startup clears within milliseconds, so retry for 5 s.
    let started = Instant::now();
    let mut p = loop {
        match fs::OpenOptions::new().read(true).write(true).open(&path) {
            Ok(p) => break p,
            Err(e)
                if matches!(e.raw_os_error(), Some(231) | Some(2))
                    && started.elapsed() < Duration::from_secs(5) =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e.into()),
        }
    };
    let body = serde_json::to_vec(req)?;
    p.write_all(&(body.len() as u32).to_le_bytes())?;
    p.write_all(&body)?;
    p.flush()?;
    let mut len = [0u8; 4];
    p.read_exact(&mut len)?;
    let mut buf = vec![0u8; u32::from_le_bytes(len) as usize];
    p.read_exact(&mut buf)?;
    Ok(serde_json::from_slice(&buf)?)
}

/// Box-average grey downscale of a BGRA frame.
fn gray(bgra: &[u8], w: u32, h: u32) -> (Vec<f32>, u32, u32) {
    let (ow, oh) = (w / GRAY_DOWNSCALE, h / GRAY_DOWNSCALE);
    let mut out = vec![0f32; (ow * oh) as usize];
    let n = (GRAY_DOWNSCALE * GRAY_DOWNSCALE) as f32;
    for y in 0..oh {
        for x in 0..ow {
            let mut s = 0u32;
            for dy in 0..GRAY_DOWNSCALE {
                for dx in 0..GRAY_DOWNSCALE {
                    let i =
                        (((y * GRAY_DOWNSCALE + dy) * w + x * GRAY_DOWNSCALE + dx) * 4) as usize;
                    s += (29 * u32::from(bgra[i])
                        + 150 * u32::from(bgra[i + 1])
                        + 77 * u32::from(bgra[i + 2]))
                        >> 8;
                }
            }
            out[(y * ow + x) as usize] = s as f32 / n;
        }
    }
    (out, ow, oh)
}

/// Best zoom and shift aligning `before` onto `after`, as (zoom, error, unzoomed_error).
/// The scored region is the upper-middle of the view: the HUD (bottom 25%) and the frame edges
/// are excluded so constant UI and border smearing do not vote.
fn best_zoom(before: &[f32], after: &[f32], w: u32, h: u32) -> (f64, f64, f64) {
    let (cx, cy) = (w as f64 / 2.0, h as f64 * 0.45);
    let (x0, x1, y0, y1) = (w / 6, w * 5 / 6, h / 10, h * 3 / 4);
    let sample = |img: &[f32], x: f64, y: f64| -> Option<f32> {
        if x < 0.0 || y < 0.0 || x >= (w - 1) as f64 || y >= (h - 1) as f64 {
            return None;
        }
        let (xi, yi) = (x as u32, y as u32);
        let (fx, fy) = ((x - xi as f64) as f32, (y - yi as f64) as f32);
        let at = |xx: u32, yy: u32| img[(yy * w + xx) as usize];
        let top = at(xi, yi) * (1.0 - fx) + at(xi + 1, yi) * fx;
        let bot = at(xi, yi + 1) * (1.0 - fx) + at(xi + 1, yi + 1) * fx;
        Some(top * (1.0 - fy) + bot * fy)
    };
    let mut best = (1.0, f64::MAX);
    let mut unzoomed = f64::MAX;
    for &s in ZOOMS {
        for dy in -SHIFT..=SHIFT {
            for dx in -SHIFT..=SHIFT {
                let (mut err, mut n) = (0f64, 0u32);
                for y in (y0..y1).step_by(2) {
                    for x in (x0..x1).step_by(2) {
                        let sx = cx + (x as f64 - cx) / s + dx as f64;
                        let sy = cy + (y as f64 - cy) / s + dy as f64;
                        if let Some(v) = sample(before, sx, sy) {
                            err += f64::from((v - after[(y * w + x) as usize]).abs());
                            n += 1;
                        }
                    }
                }
                let e = err / f64::from(n.max(1));
                if s == 1.0 && e < unzoomed {
                    unzoomed = e;
                }
                if e < best.1 {
                    best = (s, e);
                }
            }
        }
    }
    (best.0, best.1, unzoomed)
}

/// Forward motion: the best alignment zooms in, and clearly beats the unzoomed one.
fn moved_forward(zoom: (f64, f64, f64)) -> bool {
    zoom.0 > 1.0 && zoom.1 <= zoom.2 * (1.0 - MIN_ZOOM_GAIN)
}

struct Observer {
    cap: WgcWindowCapturer,
    manifest: AdapterManifest,
    calib: String,
}

struct Obs {
    bgra: Vec<u8>,
    w: u32,
    h: u32,
    gameplay: bool,
    health: Option<f64>,
    hunger: Option<f64>,
    at: Instant,
}

impl Observer {
    fn observe(&self) -> Result<Obs, Box<dyn Error>> {
        let f = self
            .cap
            .grab_fresh_frame_with_timeout(2000)?
            .0
            .ok_or("no fresh frame")?;
        let (rois, _) = resolve_hud_rois(&self.calib, &f.bgra, f.width, f.height, None)?;
        let gameplay = !detect_phase_references(&rois, &f.bgra, f.width, f.height, 0).is_empty();
        let readings = evaluate_manifest_sensors(&self.manifest, &rois, &f.bgra, f.width, f.height);
        let ratio = |k: &str| match readings.get(k) {
            Some(SensorFactValue::Ratio(r)) => Some(*r),
            _ => None,
        };
        Ok(Obs {
            gameplay,
            health: ratio("vital.health_ratio"),
            hunger: ratio("vital.hunger_ratio"),
            w: f.width,
            h: f.height,
            bgra: f.bgra,
            at: Instant::now(),
        })
    }
}

/// Brings the target to the foreground between trials (never during one).
fn foreground(hwnd: u64) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    let target = HWND(hwnd as usize as _);
    // SAFETY: plain Win32 focus calls on a window handle; an invalid handle fails harmlessly.
    // Attaching to the current foreground thread's input queue is what lets a background
    // process hand focus over; it is detached immediately.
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
    // SAFETY: read-only query.
    unsafe { GetForegroundWindow() == target }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--grade-zoom") {
        let w: u32 = args[i + 3].parse()?;
        let h: u32 = args[i + 4].parse()?;
        let load = |p: &str| -> Result<Vec<f32>, Box<dyn Error>> {
            let bgra = fs::read(p)?;
            Ok(gray(&bgra, w, h).0)
        };
        let (b, a) = (load(&args[i + 1])?, load(&args[i + 2])?);
        let z = best_zoom(&b, &a, w / GRAY_DOWNSCALE, h / GRAY_DOWNSCALE);
        println!(
            "{}",
            json!({"zoom": z.0, "error": z.1, "unzoomed_error": z.2, "forward": moved_forward(z)})
        );
        return Ok(());
    }
    let hwnd: u64 = flag(&args, "--hwnd").ok_or("--hwnd")?.parse()?;
    let stage: u32 = flag(&args, "--stage").unwrap_or("1".into()).parse()?;
    let out = PathBuf::from(flag(&args, "--out").ok_or("--out")?);
    let hold_ms: u64 = flag(&args, "--hold-ms").unwrap_or("75".into()).parse()?;
    let games = PathBuf::from(flag(&args, "--games-dir").unwrap_or("games".into()));
    let runner = PathBuf::from(
        flag(&args, "--runner").unwrap_or("dist/maelstrom-rust/bin/maelstrom-runner.exe".into()),
    );
    if stage != 1 {
        return Err(format!("stage {stage} is not built yet").into());
    }
    fs::create_dir_all(&out)?;
    let obs = Observer {
        cap: WgcWindowCapturer::open_hwnd(hwnd)?,
        manifest: serde_json::from_str(&fs::read_to_string(
            games.join("minecraft/manifest.json"),
        )?)?,
        calib: fs::read_to_string(games.join("minecraft/hud-calib.json"))?,
    };
    let receipts = out.join("trials.jsonl");
    let log = |rec: &Value| -> Result<(), Box<dyn Error>> {
        writeln!(
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&receipts)?,
            "{rec}"
        )?;
        println!("{rec}");
        Ok(())
    };
    let (mut passes, mut fails, mut trial, mut session) = (0u32, 0u32, 0u32, 0u32);
    let verdict = 'training: loop {
        // A session starts only when the owner has left the PC alone: Bedrock takes input only
        // while focused, so taking focus while the owner works would steal their keystrokes.
        wait_for_owner_idle(Duration::from_millis(OWNER_IDLE_MS));
        session += 1;
        let host_dir = out.join(format!("host_s{session:02}"));
        let mut host = Host::start(&runner, &games, &host_dir)?;
        let started = Instant::now();
        let end = loop {
            if started.elapsed() > Duration::from_secs(SESSION_SECS) {
                break "session-budget";
            }
            let status = pipe_call(&host.pipe, &json!({"command": "ll-hook-status"}))?;
            if status["hard_stop"] == true {
                host.stop();
                break 'training "stopped:owner-hard-stop";
            }
            if status["human_takeover"] == true {
                break "owner-takeover";
            }
            trial += 1;
            if !foreground(hwnd) {
                fails += 1;
                log(
                    &json!({"stage": 1, "session": session, "trial": trial, "verdict": "retry:not-foreground"}),
                )?;
                break "not-foreground";
            }
            // Idle control pair: with no input the view must not look like it zoomed.
            let idle_a = obs.observe()?;
            thread::sleep(Duration::from_millis(400));
            let before = obs.observe()?;
            let ga = gray(&idle_a.bgra, idle_a.w, idle_a.h);
            let gb = gray(&before.bgra, before.w, before.h);
            let idle_zoom = best_zoom(&ga.0, &gb.0, gb.1, gb.2);
            let pre_ok = before.gameplay && before.health.is_some_and(|h| h > 0.5);
            let mut rec = json!({
                "stage": 1, "session": session, "trial": trial, "action": "MoveForward",
                "hold_ms": hold_ms, "prediction": "scene expands (zoom > 1)",
                "idle_zoom": idle_zoom,
                "pre": {"gameplay": before.gameplay, "health": before.health, "hunger": before.hunger},
            });
            if !before.gameplay {
                // Plan recovery for an unexpected screen (inventory, pause): Escape through the
                // host, whose own keystrokes the hard-stop hook ignores. At most two presses so
                // it cannot toggle the pause menu in a loop; graded by gameplay returning.
                let mut recovered = false;
                for press in 1..=2 {
                    let _ = pipe_call(
                        &host.pipe,
                        &json!({"command": "lease-acquire", "owner": "claude-mc-train"}),
                    )?;
                    let esc = pipe_call(
                        &host.pipe,
                        &json!({"command": "actuate-manifest-action",
                        "slug": "minecraft", "hwnd": hwnd, "action_id": "CloseScreen",
                        "dry_run": false, "hold_ms": ESC_HOLD_MS, "wait_for_focus_ms": 5000}),
                    )?;
                    let _ = pipe_call(&host.pipe, &json!({"command": "lease-release"}))?;
                    let cleanup = pipe_call(
                        &host.pipe,
                        &json!({"command": "cleanup-verify", "check_os_keys": true}),
                    )?;
                    thread::sleep(Duration::from_millis(600));
                    let now = obs.observe()?;
                    log(&json!({"stage": 1, "session": session, "trial": trial,
                        "recovery": "CloseScreen", "press": press, "actuate": esc,
                        "cleanup": cleanup, "gameplay_after": now.gameplay}))?;
                    if now.gameplay {
                        recovered = true;
                        break;
                    }
                }
                if recovered {
                    continue;
                }
            }
            if !pre_ok {
                // Still not in gameplay, or too hurt: this counts toward the stall limit and
                // ends the session instead of looping on focus.
                fails += 1;
                rec["verdict"] = json!("retry:precondition");
                log(&rec)?;
                break "precondition";
            }
            if moved_forward(idle_zoom) {
                rec["verdict"] = json!("retry:animated-scene");
                log(&rec)?;
                thread::sleep(Duration::from_secs(3));
                continue;
            }
            let lease = pipe_call(
                &host.pipe,
                &json!({"command": "lease-acquire", "owner": "claude-mc-train"}),
            )?;
            let act = pipe_call(
                &host.pipe,
                &json!({"command": "actuate-manifest-action", "slug": "minecraft", "hwnd": hwnd,
                        "action_id": "MoveForward", "dry_run": false, "hold_ms": hold_ms,
                        "wait_for_focus_ms": 5000}),
            )?;
            thread::sleep(Duration::from_millis(250));
            let after = obs.observe()?;
            let release = pipe_call(&host.pipe, &json!({"command": "lease-release"}))?;
            let cleanup = pipe_call(
                &host.pipe,
                &json!({"command": "cleanup-verify", "check_os_keys": true}),
            )?;
            let ga2 = gray(&after.bgra, after.w, after.h);
            let zoom = best_zoom(&gb.0, &ga2.0, ga2.1, ga2.2);
            let damaged = matches!((before.health, after.health), (Some(b), Some(a)) if a < b);
            let clean = cleanup["ok"] == true && cleanup["os_keys_clean"] != false;
            let pass =
                act["ok"] == true && moved_forward(zoom) && after.gameplay && !damaged && clean;
            let tag = format!("t{trial:03}");
            for (name, o) in [("before", &before), ("after", &after)] {
                let g = gray(&o.bgra, o.w, o.h);
                let bytes: Vec<u8> = g.0.iter().map(|v| *v as u8).collect();
                fs::write(
                    out.join(format!("{tag}_{name}_{}x{}.gray", g.1, g.2)),
                    bytes,
                )?;
            }
            rec["lease"] = lease;
            rec["actuate"] = act;
            rec["release"] = release;
            rec["cleanup"] = cleanup;
            rec["zoom"] = json!(zoom);
            rec["post"] = json!({"gameplay": after.gameplay, "health": after.health,
                                 "hunger": after.hunger,
                                 "ms_after_before": after.at.duration_since(before.at).as_millis()});
            rec["verdict"] = json!(if pass { "pass" } else { "fail" });
            log(&rec)?;
            if !clean {
                host.stop();
                break 'training "stopped:cleanup-not-clean";
            }
            if pass {
                passes += 1;
                fails = 0;
            } else {
                passes = 0;
                fails += 1;
            }
            if passes >= GRADUATE_AFTER {
                host.stop();
                break 'training "graduated";
            }
            if fails >= STALL_AFTER {
                break "stall";
            }
            thread::sleep(Duration::from_millis(1500));
        };
        host.stop();
        log(&json!({"session": session, "ended": end, "passes": passes, "fails": fails}))?;
        if fails >= STALL_AFTER {
            break "stalled";
        }
    };
    let summary = json!({"stage": stage, "verdict": verdict, "trials": trial,
                         "sessions": session, "hold_ms": hold_ms});
    fs::write(out.join("summary.json"), summary.to_string())?;
    println!("{summary}");
    Ok(())
}

/// Owner idle time before a session takes focus: the 3 s sustained-quiet rule AGENTS.md uses
/// for NORMAL auto-resume.
const OWNER_IDLE_MS: u64 = 3_000;
/// Session budget from the plan (30 min), then a clean stop and a fresh session.
const SESSION_SECS: u64 = 30 * 60;

/// Blocks until no keyboard or mouse input has reached Windows for `idle`. Polls
/// `GetLastInputInfo` every 250 ms and restarts the clock whenever its timestamp changes, so no
/// tick-count arithmetic is needed.
fn wait_for_owner_idle(idle: Duration) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let last = || {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: `info` is a valid, correctly sized out-parameter.
        let _ = unsafe { GetLastInputInfo(&mut info) };
        info.dwTime
    };
    let (mut seen, mut since) = (last(), Instant::now());
    while since.elapsed() < idle {
        thread::sleep(Duration::from_millis(250));
        let now = last();
        if now != seen {
            (seen, since) = (now, Instant::now());
        }
    }
}

/// The resident input owner for one session: `--serve-pipe --with-ll-hooks`, stopped by its
/// stop file so it releases the lease and unhooks cleanly.
struct Host {
    child: std::process::Child,
    stop_file: PathBuf,
    pipe: String,
}

/// Any exit path (graduation, stall, error) stops the host, so it never outlives the trainer
/// holding hooks or a lease.
impl Drop for Host {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            self.stop();
        }
    }
}

impl Host {
    fn start(runner: &PathBuf, games: &PathBuf, dir: &PathBuf) -> Result<Self, Box<dyn Error>> {
        fs::create_dir_all(dir)?;
        let dir = fs::canonicalize(dir)?;
        let stop_file = dir.join("stop");
        let _ = fs::remove_file(&stop_file);
        let log = dir.join("host.log");
        let child = std::process::Command::new(runner)
            .arg("--serve-pipe")
            .arg(dir.join("data"))
            .arg("--games-dir")
            .arg(games)
            .arg("--stop-file")
            .arg(&stop_file)
            .arg("--with-ll-hooks")
            .stdout(fs::File::create(&log)?)
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(15) {
            thread::sleep(Duration::from_millis(300));
            let text = fs::read_to_string(&log).unwrap_or_default();
            if let Some(name) = text.split(r"\\.\pipe\").nth(1) {
                let pipe = name
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_string();
                return Ok(Self {
                    child,
                    stop_file,
                    pipe,
                });
            }
        }
        Err("host did not start listening".into())
    }

    fn stop(&mut self) {
        let _ = fs::write(&self.stop_file, b"");
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(200));
        }
        let _ = self.child.kill();
    }
}
