#![cfg(windows)]
use maelstrom_platform::deck_pipe_server::pipe_name_for_root;
use serde_json::{json, Value};
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
struct Host(Child);
impl Host {
    fn start(root: &Path) -> Self {
        Self(
            Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
                .arg("--serve-pipe")
                .arg(root)
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}
fn call(pipe: &str, req: Value) -> Value {
    let start = Instant::now();
    let mut f = loop {
        match OpenOptions::new().read(true).write(true).open(pipe) {
            Ok(f) => break f,
            Err(e) => {
                assert!(start.elapsed() < Duration::from_secs(10), "{e}");
                thread::sleep(Duration::from_millis(2));
            }
        }
    };
    let mut packet = Vec::new();
    let b = serde_json::to_vec(&req).unwrap();
    packet.extend((b.len() as u32).to_le_bytes());
    packet.extend(b);
    f.write_all(&packet).unwrap();
    let mut size = [0; 4];
    f.read_exact(&mut size).unwrap();
    let mut b = vec![0; u32::from_le_bytes(size) as usize];
    f.read_exact(&mut b).unwrap();
    serde_json::from_slice(&b).unwrap()
}
fn exercise(legacy: bool) {
    let root = tempfile::tempdir().unwrap();
    let p = pipe_name_for_root(root.path());
    let r = format!("{p}-observations");
    let source = json!({"game_id":"fixture","provider_id":"label","target_pid":1,"target_hwnd":2});
    let arm = || {
        call(
            &p,
            json!({"command":"observe-label-once","id":"wait","source":source,"label":"Ready"}),
        )
    };
    let send = |ms: u64, h: u64, label: &str| {
        call(
            &p,
            json!({"command":"data-ingest-adapter-snapshot","snapshot":{"identity":{"game_id":"fixture","provider_id":"label","target_pid":1,"target_hwnd":h,"observation_id":format!("{ms}-{h}"),"provider_present":true,"captured_ms":ms},"active_ui_prompt":label}}),
        )
    };
    let history = || call(&r, json!({"command":"since","after":0}));
    let context = || {
        call(
            &p,
            json!({"command":"data-subscriber-readback","subscriber_id":"verifier"}),
        )
    };
    let latest = || call(&r, json!({"command":"latest","source":source}));
    let h = Host::start(root.path());
    assert_eq!(arm()["ok"], true);
    assert_eq!(send(100, 2, "Waiting")["ok"], true);
    drop(h);
    if legacy {
        rusqlite::Connection::open(root.path().join("resident-observations.sqlite"))
            .unwrap()
            .execute("DROP TABLE ingest_marks", [])
            .unwrap();
    }
    let h = Host::start(root.path());
    assert_eq!(latest(), json!({"ok":true,"latest":null}));
    assert!(arm()["completed_seq"].is_null());
    assert_eq!(send(110, 3, "Ready")["ok"], true);
    let before = (context(), latest(), history(), arm());
    assert_eq!(before.0["ok"], true);
    assert_eq!(before.2["records"].as_array().unwrap().len(), 2);
    assert!(before.3["completed_seq"].is_null());
    let late = send(99, 2, "Ready");
    assert_eq!(late["ok"], false);
    assert!(late.to_string().contains("stale observation"));
    assert_eq!((context(), latest(), history(), arm()), before);
    assert_eq!(send(120, 2, "Ready")["ok"], true);
    let complete = arm();
    assert_eq!(complete["completed_seq"], 3);
    assert_eq!(latest()["latest"]["seq"], 3);
    assert_eq!(history()["records"].as_array().unwrap().len(), 3);
    assert_eq!(send(120, 2, "Ready")["ok"], false);
    assert_eq!(arm(), complete);
    drop(h);
    let _h = Host::start(root.path());
    assert_eq!(arm(), complete);
    assert_eq!(send(120, 2, "Ready")["ok"], false);
    assert_eq!(history()["records"].as_array().unwrap().len(), 3);
    println!("legacy={legacy}: 99 rejected, service/latest/history/card invariant; 120 yielded sole receipt seq 3, duplicate rejected before and after restart");
}
#[test]
fn crash_restores_ordering_without_restoring_facts() {
    exercise(false)
}
#[test]
fn existing_recorder_upgrades_before_accepting_observations() {
    exercise(true)
}

#[test]
fn idle_serve_pipe_exits_quiescently_on_stop_file_without_client_and_executes_no_post_stop_command()
{
    let root = tempfile::tempdir().unwrap();
    let stop_file = root.path().join("resident.stop");
    let pipe = pipe_name_for_root(root.path());

    // 1. Completely idle --serve-pipe host with zero client traffic must exit promptly when
    //    `--stop-file` appears, without requiring a wake-up pipe request.
    let mut idle_child = Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--serve-pipe")
        .arg(root.path())
        .arg("--stop-file")
        .arg(&stop_file)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(200));
    assert!(
        idle_child.try_wait().unwrap().is_none(),
        "idle host should remain alive before stop-file is created"
    );
    let t0 = Instant::now();
    std::fs::write(&stop_file, b"stop").unwrap();
    let status = loop {
        if let Some(st) = idle_child.try_wait().unwrap() {
            break st;
        }
        if t0.elapsed() >= Duration::from_secs(2) {
            let _ = idle_child.kill();
            let _ = idle_child.wait();
            panic!(
                "idle --serve-pipe host did not exit within 2s of stop-file creation without a client"
            );
        }
        thread::sleep(Duration::from_millis(15));
    };
    assert!(
        status.success(),
        "idle host exited with non-zero status: {status}"
    );

    // 2. Host that served a real request and then went idle must also exit quiescently on
    //    `--stop-file` without a wake-up client, and must not execute any post-stop command.
    std::fs::remove_file(&stop_file).unwrap();
    let mut active_child = Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--serve-pipe")
        .arg(root.path())
        .arg("--stop-file")
        .arg(&stop_file)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let first = call(
        &pipe,
        json!({
            "command": "data-ingest-adapter-snapshot",
            "snapshot": {
                "identity": {
                    "game_id": "fixture",
                    "provider_id": "label",
                    "target_pid": 1,
                    "target_hwnd": 2,
                    "observation_id": "pre-stop-100",
                    "provider_present": true,
                    "captured_ms": 100
                },
                "active_ui_prompt": "Ready"
            }
        }),
    );
    assert_eq!(first["ok"], true, "{first}");

    thread::sleep(Duration::from_millis(150));
    let t1 = Instant::now();
    std::fs::write(&stop_file, b"stop").unwrap();
    let status2 = loop {
        if let Some(st) = active_child.try_wait().unwrap() {
            break st;
        }
        if t1.elapsed() >= Duration::from_secs(2) {
            let _ = active_child.kill();
            let _ = active_child.wait();
            panic!("active-then-idle --serve-pipe host did not exit within 2s of stop-file");
        }
        thread::sleep(Duration::from_millis(15));
    };
    assert!(
        status2.success(),
        "active-then-idle host exited with non-zero status: {status2}"
    );

    // 3. Starting with an existing stop-file must exit immediately and leave the observation
    //    store untouched (1 frame total).
    let mut pre_stopped = Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--serve-pipe")
        .arg(root.path())
        .arg("--stop-file")
        .arg(&stop_file)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let t2 = Instant::now();
    let status3 = loop {
        if let Some(st) = pre_stopped.try_wait().unwrap() {
            break st;
        }
        if t2.elapsed() >= Duration::from_secs(2) {
            let _ = pre_stopped.kill();
            let _ = pre_stopped.wait();
            panic!("pre-stopped --serve-pipe host did not exit immediately");
        }
        thread::sleep(Duration::from_millis(15));
    };
    assert!(status3.success(), "pre-stopped host failed: {status3}");
    let conn =
        rusqlite::Connection::open(root.path().join("resident-observations.sqlite")).unwrap();
    let frame_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM frames", [], |r| r.get(0))
        .unwrap();
    assert_eq!(frame_count, 1, "no post-stop command may execute or record");
}
