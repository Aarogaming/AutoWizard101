//! Offline end-to-end contracts for the agent bridge loopback transport.
//!
//! The bridge binary is spawned with a temporary config. No game process is attached, no host pipe
//! is opened by this test process, no input is dispatched, and every request uses a synthetic token.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Bridge(Child);

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn digest(secret: &str) -> String {
    maelstrom_core::virtual_patch::sha256_hex(secret.as_bytes())
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "maelstrom-agent-bridge-e2e-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create scratch");
    dir
}

fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind probe");
    let port = listener.local_addr().expect("probe addr").port();
    drop(listener);
    port
}

fn config(port: u16, agents: Value) -> Value {
    json!({
        "schema_version": 1,
        "bind_ip": "127.0.0.1",
        "port": port,
        "workspaces": [],
        "agents": agents,
    })
}

fn request(port: u16, payload: &Value) -> Value {
    let mut stream = TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().expect("parse addr"),
        Duration::from_secs(2),
    )
    .expect("connect bridge");
    let mut line = serde_json::to_string(payload).expect("serialise request");
    line.push('\n');
    stream.write_all(line.as_bytes()).expect("send request");
    let mut reader = BufReader::new(stream);
    let mut response = String::new();
    reader.read_line(&mut response).expect("read response");
    serde_json::from_str(response.trim()).expect("valid JSON response")
}

fn wait_ready(port: u16) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("bridge did not listen on {port}");
}

#[test]
fn observe_succeeds_actuate_is_denied_bad_tokens_fail_and_config_reloads() {
    let dir = scratch();
    let config_path = dir.join("bridge.json");
    let port = free_port();
    let initial = config(
        port,
        json!([{
            "agent_id": "codex",
            "token_sha256_hex": digest("codex-secret"),
            "privilege": "ObserveOnly",
        }]),
    );
    std::fs::write(
        &config_path,
        serde_json::to_string(&initial).expect("serialise config"),
    )
    .expect("write config");

    let bridge = Bridge(
        Command::new(env!("CARGO_BIN_EXE_maelstrom-agent-bridge"))
            .arg("--config")
            .arg(&config_path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn bridge"),
    );
    wait_ready(port);

    let observe = request(
        port,
        &json!({
            "schema_version": 1,
            "agent_id": "codex",
            "token": "codex-secret",
            "tool": "list_workspaces",
            "arguments": {},
        }),
    );
    assert_eq!(
        observe["ok"], true,
        "observe tool must be allowed: {observe}"
    );

    let actuate = request(
        port,
        &json!({
            "schema_version": 1,
            "agent_id": "codex",
            "token": "codex-secret",
            "tool": "send_deck_pipe_command",
            "arguments": {"pipe_name": "\\\\.\\pipe\\none", "command_json": "{}"},
        }),
    );
    assert_eq!(actuate["ok"], false, "Actuate must be denied: {actuate}");
    assert_eq!(actuate["error"]["code"], -32002);

    let bad_token = request(
        port,
        &json!({
            "schema_version": 1,
            "agent_id": "codex",
            "token": "wrong-secret",
            "tool": "list_workspaces",
            "arguments": {},
        }),
    );
    assert_eq!(bad_token["ok"], false);
    assert_eq!(bad_token["error"]["code"], -32001);

    // Rewrite the config while the listener is running. The bridge reloads it per connection, so
    // the second agent is usable without a restart.
    let reloaded = config(
        port,
        json!([
            {
                "agent_id": "codex",
                "token_sha256_hex": digest("codex-secret"),
                "privilege": "ObserveOnly",
            },
            {
                "agent_id": "claude",
                "token_sha256_hex": digest("claude-secret"),
                "privilege": "ObserveOnly",
            },
        ]),
    );
    std::fs::write(
        &config_path,
        serde_json::to_string(&reloaded).expect("serialise reloaded"),
    )
    .expect("rewrite config");
    let second = request(
        port,
        &json!({
            "schema_version": 1,
            "agent_id": "claude",
            "token": "claude-secret",
            "tool": "list_workspaces",
            "arguments": {},
        }),
    );
    assert_eq!(
        second["ok"], true,
        "reloaded agent must be admitted: {second}"
    );

    drop(bridge);
    let _ = std::fs::remove_dir_all(Path::new(&dir));
}
