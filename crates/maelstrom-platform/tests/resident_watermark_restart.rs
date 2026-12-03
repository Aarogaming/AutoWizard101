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
