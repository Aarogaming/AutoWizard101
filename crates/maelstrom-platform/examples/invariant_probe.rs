//! Observe-only burst probe: captures several WGC frames from one window over a short span and
//! prints the visual invariant mask (`#` constant = UI candidate, `.` changing = background).
//! Sends no input.
//!
//! Usage: `invariant_probe --hwnd <HWND> [--frames 8] [--gap-ms 250] [--save-dir <dir>] [--exposure <out.bgra>]`

use maelstrom_platform::visual_invariant::{invariant_mask, long_exposure};
use std::{env, error::Error, fs, thread, time::Duration};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let hwnd: u64 = flag("--hwnd").ok_or("--hwnd <HWND> is required")?.parse()?;
    let n: usize = flag("--frames").map_or(Ok(8), |v| v.parse())?;
    let gap: u64 = flag("--gap-ms").map_or(Ok(250), |v| v.parse())?;
    let cap = maelstrom_platform::wgc_capture::WgcWindowCapturer::open_hwnd(hwnd)?;
    let mut frames = Vec::new();
    let (mut w, mut h) = (0, 0);
    for i in 0..n {
        if i > 0 {
            thread::sleep(Duration::from_millis(gap));
        }
        let f = cap
            .grab_frame_with_timeout(2000)?
            .0
            .ok_or("no fresh frame")?;
        (w, h) = (f.width, f.height);
        if let Some(dir) = flag("--save-dir") {
            fs::create_dir_all(&dir)?;
            fs::write(format!("{dir}/frame_{i:02}.bgra"), &f.bgra)?;
        }
        frames.push(f.bgra);
    }
    let refs: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
    if let Some(out) = flag("--exposure") {
        fs::write(&out, long_exposure(&refs, w, h)?)?;
    }
    let m = invariant_mask(&refs, w, h)?;
    println!(
        "{{\"width\":{w},\"height\":{h},\"frames\":{},\"changed_permille\":{},\"conclusive\":{}}}",
        m.frames,
        m.changed_permille,
        m.conclusive()
    );
    for row in m.ascii() {
        println!("{row}");
    }
    Ok(())
}
