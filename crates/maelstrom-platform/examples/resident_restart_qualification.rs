//! Run from the repository root with a fresh data directory and the runner path.
#[cfg(windows)]
mod qualification {
    use serde_json::{json, Value};
    use std::{
        env,
        fs::OpenOptions,
        io::{Read, Write},
        path::Path,
        thread,
        time::{Duration, Instant},
    };
    fn rpc(pipe: &str, req: Value) -> Value {
        let start = Instant::now();
        let mut f = loop {
            match OpenOptions::new().read(true).write(true).open(pipe) {
                Ok(f) => break f,
                Err(e) => {
                    assert!(start.elapsed() < Duration::from_secs(4), "{e}");
                    thread::sleep(Duration::from_micros(250));
                }
            }
        };
        let bytes = serde_json::to_vec(&req).unwrap();
        let mut msg = (bytes.len() as u32).to_le_bytes().to_vec();
        msg.extend(bytes);
        f.write_all(&msg).unwrap();
        let mut n = [0; 4];
        f.read_exact(&mut n).unwrap();
        let mut b = vec![0; u32::from_le_bytes(n) as usize];
        f.read_exact(&mut b).unwrap();
        serde_json::from_slice(&b).unwrap()
    }

    use maelstrom_platform::deck_pipe_server::pipe_name_for_root;

    use windows::{core::w, Win32::UI::WindowsAndMessaging::*};

    fn stats(mut a: Vec<u64>) -> Value {
        a.sort();
        let n = a.len();
        json!({"n":n,"p95_us":a[(95*n).div_ceil(100)-1],"p99_us":a[(99*n).div_ceil(100)-1]})
    }
    pub fn run() {
        let a: Vec<_> = env::args().collect();
        let root = Path::new(&a[1]);
        let pipe = pipe_name_for_root(root);
        let rd = format!("{pipe}-observations");
        let src = json!({"game_id":"w101","provider_id":"rust-host-sensors:wgc-cached"});
        let latest = json!({"command":"latest","source":src});
        let arm = json!({"command":"observe-label-once","id":"qualification","label":"Open Harbor","source":src});
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Waiting Harbor"),
                WS_POPUP | WS_VISIBLE | WINDOW_STYLE(1),
                50,
                45,
                480,
                110,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let mut expected = vec![];
        let mut cold = vec![];
        let mut delivery = vec![];
        let mut samples = vec![];
        let mut recorder = vec![];
        let mut receipt = None;
        let mut cursor = 0;
        for phase in 0..2 {
            let t = Instant::now();
            let mut host = std::process::Command::new(&a[2])
                .args(["--serve-pipe", &a[1], "--games-dir", "games"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let childguard = Guard(&mut host);
            let initial = rpc(&rd, latest.clone());
            cold.push(t.elapsed().as_micros() as u64);
            assert_eq!(initial["ok"], true);
            assert!(initial["latest"].is_null());
            let ar = rpc(&pipe, arm.clone());
            assert_eq!(ar["ok"], true);
            if phase == 1 {
                assert_eq!(ar["completed_seq"], receipt.unwrap())
            }
            assert_eq!(
                rpc(
                    &pipe,
                    json!({"command":"capture-open","hwnd":window.0 as usize})
                )["ok"],
                true
            );
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let mut readers = vec![];
            for role in 0..2 {
                let endpoint = rd.clone();
                let request = latest.clone();
                let st = stop.clone();
                readers.push(thread::spawn(move || {
                    let mut times = vec![];
                    let mut ids = vec![];
                    while !st.load(std::sync::atomic::Ordering::Relaxed) {
                        let now = Instant::now();
                        let v = rpc(&endpoint, request.clone());
                        assert_eq!(v["ok"], true);
                        times.push(now.elapsed().as_micros() as u64);
                        if let Some(seq) = v["latest"]["seq"].as_i64() {
                            ids.push(seq)
                        }
                        thread::sleep(Duration::from_millis(if role == 0 { 2 } else { 75 }));
                    }
                    (times, ids)
                }));
            }
            for i in 0..64 {
                let open = i % 2 == 1;
                unsafe {
                    SetWindowTextW(
                        window,
                        if open {
                            w!("Open Harbor")
                        } else {
                            w!("Waiting Harbor")
                        },
                    )
                    .unwrap();
                }
                let deadline = Instant::now();
                loop {
                    assert!(deadline.elapsed() < Duration::from_secs(4));
                    unsafe {
                        let mut m = MSG::default();
                        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                            let _ = TranslateMessage(&m);
                            DispatchMessageW(&m);
                        }
                    }
                    let start = Instant::now();
                    let f = rpc(&pipe, json!({"command":"capture-frame-meta","wait_ms":60}));
                    if f["has_frame"] != true {
                        continue;
                    }
                    let s = rpc(
                        &pipe,
                        json!({"command":"evaluate-sensors","slug":"w101","use_cached_frame":true,"rois":{"hud.interactionPrompt":{"x":0,"y":0,"width":f["width"],"height":f["height"]}}}),
                    );
                    let v = rpc(&rd, latest.clone());
                    let label = if open {
                        "Open Harbor"
                    } else {
                        "Waiting Harbor"
                    };
                    if s["readings"]["hud.prompt_text"]["value"] == label {
                        assert_eq!(
                            v["latest"]["snapshot"]["context"]["active_ui_prompt"],
                            label
                        );
                        expected.push(v["latest"]["seq"].as_i64().unwrap());
                        delivery.push(start.elapsed().as_micros() as u64);
                        break;
                    }
                }
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            for reader in readers {
                let (ts, ids) = reader.join().unwrap();
                assert!(!ids.is_empty() && ids.windows(2).all(|w| w[1] >= w[0]));
                samples.push(json!({"latency":stats(ts),"first_seq":ids[0],"last_seq":ids.last()}));
            }
            let done = rpc(&pipe, arm.clone());
            let seq = done["completed_seq"].as_i64().unwrap();
            if let Some(old) = receipt {
                assert_eq!(old, seq)
            }
            receipt = Some(seq);
            // Deliberately leave most recorder entries unread until after the hard restart.
            for _ in 0..if phase == 0 { 1 } else { 128 } {
                let v = rpc(&rd, json!({"command":"since","after":cursor}));
                let rows = v["records"].as_array().unwrap();
                if rows.is_empty() {
                    break;
                }
                for row in rows {
                    let n = row["seq"].as_i64().unwrap();
                    assert_eq!(n, cursor + 1);
                    cursor = n;
                    recorder.push(n);
                }
            }
            childguard.0.kill().unwrap();
            childguard.0.wait().unwrap();
            drop(childguard);
        }
        unsafe {
            DestroyWindow(window).unwrap();
        }
        assert!(expected.iter().all(|v| recorder.contains(v)));
        assert_eq!(receipt, Some(expected[1]));
        println!(
            "{}",
            json!({"cold_first_read_us":cold,"coach_hud_per_phase":samples,"capture_to_latest":stats(delivery),"matched_frames":expected.len(),"recorder_rows":recorder.len(),"receipt_seq":receipt})
        );
    }
    struct Guard<'a>(&'a mut std::process::Child);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
#[cfg(windows)]
fn main() {
    qualification::run();
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Requires Windows Graphics Capture");
    std::process::exit(2);
}
