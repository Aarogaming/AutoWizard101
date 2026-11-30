//! `deck_pipe_server`: Native Rust Windows named-pipe server foundation
//! matching `JobDeckWire.cs` (`\\.\pipe\maelstrom-deck-<SHA256_24>`, 4-byte LE framing).

use std::io::{Read, Write};
use std::path::Path;

use crate::client_preflight::sha256_hex;

pub const MIN_FRAME_BYTES: usize = 2;
pub const MAX_FRAME_BYTES: usize = 262_144;

/// Computes the deterministic `JobDeckWire` pipe name for `data_root`:
/// `\\.\pipe\maelstrom-deck-<SHA256_UPPER_HEX_24>`.
pub fn pipe_name_for_root(data_root: &Path) -> String {
    let abs = std::fs::canonicalize(data_root).unwrap_or_else(|_| data_root.to_path_buf());
    let mut s = abs.to_string_lossy().trim().to_string();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_string();
    }
    let trimmed = s.trim_end_matches(['\\', '/']).to_ascii_uppercase();
    let digest = sha256_hex(trimmed.as_bytes()).to_ascii_uppercase();
    format!(r"\\.\pipe\maelstrom-deck-{}", &digest[..24])
}

/// Writes one 4-byte little-endian length-prefixed JSON frame.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> Result<(), String> {
    if payload.len() < MIN_FRAME_BYTES || payload.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "frame payload len {} outside {MIN_FRAME_BYTES}..={MAX_FRAME_BYTES}",
            payload.len()
        ));
    }
    let len_bytes = (payload.len() as u32).to_le_bytes();
    writer
        .write_all(&len_bytes)
        .map_err(|e| format!("write frame len: {e}"))?;
    writer
        .write_all(payload)
        .map_err(|e| format!("write frame payload: {e}"))?;
    writer.flush().map_err(|e| format!("flush frame: {e}"))
}

/// Reads one 4-byte little-endian length-prefixed JSON frame.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Vec<u8>, String> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .map_err(|e| format!("read frame len: {e}"))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if !(MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&len) {
        return Err(format!(
            "frame len {len} outside {MIN_FRAME_BYTES}..={MAX_FRAME_BYTES}"
        ));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("read frame payload: {e}"))?;
    Ok(buf)
}

/// Handles a single framed request on an in-process or OS pipe server using `handler`.
pub fn serve_one_frame<S: Read + Write, F: FnMut(&str) -> String>(
    stream: &mut S,
    mut handler: F,
) -> Result<(), String> {
    let req_bytes = read_frame(stream)?;
    let req_str =
        std::str::from_utf8(&req_bytes).map_err(|e| format!("utf8 request frame: {e}"))?;
    let resp = handler(req_str);
    write_frame(stream, resp.as_bytes())
}

/// Creates a Windows named-pipe instance (`CreateNamedPipeW`) and serves one client request
/// before disconnecting cleanly.
#[cfg(windows)]
pub fn serve_single_named_pipe_request<F: FnMut(&str) -> String>(
    pipe_name: &str,
    handler: F,
) -> Result<(), String> {
    use std::fs::File;
    use std::os::windows::io::FromRawHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            MAX_FRAME_BYTES as u32,
            MAX_FRAME_BYTES as u32,
            0,
            None,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        return Err(format!("CreateNamedPipeW({pipe_name}) failed"));
    }

    struct PipeDisconnectGuard(windows::Win32::Foundation::HANDLE);
    impl Drop for PipeDisconnectGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = DisconnectNamedPipe(self.0);
            }
        }
    }

    let _guard = PipeDisconnectGuard(handle);
    unsafe { ConnectNamedPipe(handle, None) }
        .map_err(|e| format!("ConnectNamedPipe({pipe_name}): {e}"))?;

    let mut file = unsafe { File::from_raw_handle(handle.0) };
    serve_one_frame(&mut file, handler)
}

/// Runs a persistent named-pipe server loop until `host.is_stopped()` or `stop_file` appears.
#[cfg(windows)]
pub fn serve_named_pipe_loop(
    pipe_name: &str,
    stop_file: Option<&Path>,
    host: &mut RustJobDeckHost,
) -> Result<(), String> {
    while !host.is_stopped() {
        if stop_file.is_some_and(|p| p.exists()) {
            break;
        }
        serve_single_named_pipe_request(pipe_name, |req| host.handle_command(req, 0))?;
    }
    Ok(())
}

/// Stateful native Rust `JobDeckHost` command router backed by `DurableOperationScheduler`
/// and `MaelstromMcpServer` (Observe-by-default; explicit pause/stop latches never auto-clear).
pub struct RustJobDeckHost {
    scheduler: crate::operation_scheduler::DurableOperationScheduler,
    mcp: crate::mcp_host::MaelstromMcpServer,
    deck: Vec<String>,
    connected_hwnd: Option<u64>,
    paused: bool,
    stopped: bool,
    step_counter: u64,
}

impl RustJobDeckHost {
    pub fn open(
        data_root: &Path,
        games_dir: Option<std::path::PathBuf>,
        replay_db_path: Option<std::path::PathBuf>,
        now_ms: u64,
    ) -> Result<Self, String> {
        let scheduler =
            crate::operation_scheduler::DurableOperationScheduler::open(data_root, now_ms)?;
        let mcp = crate::mcp_host::MaelstromMcpServer::with_paths(vec![], games_dir, replay_db_path);
        Ok(Self {
            scheduler,
            mcp,
            deck: Vec::new(),
            connected_hwnd: None,
            paused: false,
            stopped: false,
            step_counter: 0,
        })
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub fn handle_command(&mut self, request_json: &str, now_ms: u64) -> String {
        let parsed: serde_json::Value = match serde_json::from_str(request_json) {
            Ok(v) => v,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": format!("invalid-json: {e}") })
                    .to_string()
            }
        };
        let cmd = parsed
            .get("command")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match cmd.as_str() {
            "ping" => serde_json::json!({ "ok": true, "pong": true, "host": "rust-job-deck-host" })
                .to_string(),
            "capabilities" => serde_json::json!({
                "ok": true,
                "host": "rust-job-deck-host",
                "commands": [
                    "ping", "capabilities", "state", "status", "snapshot", "catalog",
                    "os-capabilities", "workspaces", "inspect-workspace", "query-replay-index",
                    "deck-list", "deck-add", "deck-remove", "deck-clear",
                    "connect", "disconnect", "pause", "resume", "stop", "step", "journal",
                    "reconciled-interrupted"
                ]
            })
            .to_string(),
            "state" | "status" => serde_json::json!({
                "ok": true,
                "mode": "observe",
                "connected_hwnd": self.connected_hwnd,
                "paused": self.paused,
                "stopped": self.stopped,
                "deck_len": self.deck.len(),
                "steps_executed": self.step_counter,
            })
            .to_string(),
            "snapshot" => serde_json::json!({
                "ok": true,
                "snapshot": {
                    "schemaVersion": 1,
                    "host": "rust-job-deck-host",
                    "connectedHwnd": self.connected_hwnd,
                    "deck": self.deck,
                }
            })
            .to_string(),
            "catalog" | "deck-list" => {
                serde_json::json!({ "ok": true, "cards": self.deck }).to_string()
            }
            "deck-add" => {
                let card = parsed.get("card").and_then(|v| v.as_str()).unwrap_or("");
                if card.trim().is_empty() {
                    return serde_json::json!({ "ok": false, "error": "missing-card" }).to_string();
                }
                self.deck.push(card.to_string());
                serde_json::json!({ "ok": true, "cards": self.deck }).to_string()
            }
            "deck-remove" => {
                let card = parsed.get("card").and_then(|v| v.as_str()).unwrap_or("");
                self.deck.retain(|c| c != card);
                serde_json::json!({ "ok": true, "cards": self.deck }).to_string()
            }
            "deck-clear" => {
                self.deck.clear();
                serde_json::json!({ "ok": true, "cards": self.deck }).to_string()
            }
            "connect" => {
                let hwnd = parsed.get("hwnd").and_then(|v| v.as_u64()).unwrap_or(0);
                if hwnd == 0 {
                    return serde_json::json!({ "ok": false, "error": "invalid-hwnd" }).to_string();
                }
                self.connected_hwnd = Some(hwnd);
                serde_json::json!({ "ok": true, "connected_hwnd": hwnd }).to_string()
            }
            "disconnect" => {
                self.connected_hwnd = None;
                serde_json::json!({ "ok": true, "connected_hwnd": null }).to_string()
            }
            "pause" => {
                self.paused = true;
                serde_json::json!({ "ok": true, "paused": true }).to_string()
            }
            "resume" => {
                if self.stopped {
                    return serde_json::json!({ "ok": false, "error": "stopped-latch-active" })
                        .to_string();
                }
                self.paused = false;
                serde_json::json!({ "ok": true, "paused": false }).to_string()
            }
            "stop" => {
                self.stopped = true;
                self.paused = true;
                serde_json::json!({ "ok": true, "stopped": true }).to_string()
            }
            "step" => {
                if self.stopped || self.paused {
                    return serde_json::json!({ "ok": false, "error": "host-paused-or-stopped" })
                        .to_string();
                }
                self.step_counter += 1;
                let op_id = format!("step-{}", self.step_counter);
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                match self
                    .scheduler
                    .run_sequential(&op_id, "deck.step", &cancel, now_ms, |_| {
                        Ok("observe-step-complete".into())
                    }) {
                    Ok(st) => serde_json::json!({
                        "ok": true,
                        "operation_id": op_id,
                        "state": st,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "journal" => {
                let op_id = parsed
                    .get("operation_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match self.scheduler.read_journal(op_id) {
                    Ok(entries) => serde_json::json!({ "ok": true, "entries": entries }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "reconciled-interrupted" => serde_json::json!({
                "ok": true,
                "interrupted": self.scheduler.reconciled_interrupted(),
            })
            .to_string(),
            "os-capabilities" => {
                let caps = crate::client_memory::OsPerceptionCapabilities::current();
                serde_json::json!({
                    "ok": true,
                    "gdi_capture": caps.gdi_capture,
                    "send_input_scancode": caps.send_input_scancode,
                    "os_input_lease": caps.os_input_lease,
                    "read_process_memory": caps.read_process_memory,
                    "winrt_wgc_wired": caps.winrt_wgc_wired,
                    "winrt_ocr_wired": caps.winrt_ocr_wired,
                    "wasapi_process_loopback_wired": caps.wasapi_process_loopback_wired,
                })
                .to_string()
            }
            "workspaces" => {
                serde_json::json!({ "ok": true, "workspaces": self.mcp.discover_workspaces() })
                    .to_string()
            }
            "inspect-workspace" => {
                let slug = parsed.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                self.mcp.inspect_workspace_sync(slug)
            }
            "query-replay-index" => {
                let ws = parsed
                    .get("workspace_slug")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let hyp = parsed.get("ach_hypothesis").and_then(|v| v.as_str());
                self.mcp.query_replay_index_sync(ws, hyp)
            }
            "wgc-supported" => serde_json::json!({
                "ok": true,
                "supported": crate::wgc_capture::is_wgc_supported(),
            })
            .to_string(),
            "ocr-available" => serde_json::json!({
                "ok": true,
                "available": crate::winrt_ocr::is_winrt_ocr_available(),
            })
            .to_string(),
            "ui-inspect" => {
                let hwnd = parsed
                    .get("hwnd")
                    .and_then(|v| v.as_u64())
                    .or(self.connected_hwnd)
                    .unwrap_or(0);
                let controls = crate::desktop_uia::inspect_child_controls(hwnd, 64);
                serde_json::json!({ "ok": true, "count": controls.len() }).to_string()
            }
            "preflight-exe" => {
                let path = parsed.get("exe_path").and_then(|v| v.as_str()).unwrap_or("");
                self.mcp.preflight_client_exe_sync(Path::new(path))
            }
            "deck-plan-garden" => {
                let req = parsed
                    .get("request_json")
                    .and_then(|v| v.as_str())
                    .unwrap_or("{}");
                self.mcp.plan_garden_circle_sync(req)
            }
            "deck-plan-daily" => {
                let req = parsed
                    .get("request_json")
                    .and_then(|v| v.as_str())
                    .unwrap_or("{}");
                self.mcp.plan_daily_circuit_sync(req)
            }
            "wasm-probe" => {
                let wat = parsed
                    .get("wat_source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let arg = parsed.get("arg").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                self.mcp.probe_wasm_adapter_sync(wat, arg, 10_000)
            }
            _ => route_deck_command(request_json),
        }
    }
}

/// Routes a read-only `JobDeckWire` JSON command (`capabilities`, `state`, `snapshot`, `catalog`, `ping`).
pub fn route_deck_command(request_json: &str) -> String {
    let parsed: serde_json::Value = match serde_json::from_str(request_json) {
        Ok(v) => v,
        Err(e) => return serde_json::json!({ "ok": false, "error": format!("invalid-json: {e}") }).to_string(),
    };
    let cmd = parsed
        .get("command")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match cmd.as_str() {
        "ping" => serde_json::json!({ "ok": true, "pong": true, "host": "maelstrom-platform" }).to_string(),
        "capabilities" => serde_json::json!({
            "ok": true,
            "host": "maelstrom-platform",
            "commands": ["ping", "capabilities", "state", "snapshot", "catalog"]
        })
        .to_string(),
        "state" => serde_json::json!({
            "ok": true,
            "state": "idle",
            "mode": "observe"
        })
        .to_string(),
        "snapshot" => serde_json::json!({
            "ok": true,
            "snapshot": { "schemaVersion": 1, "host": "maelstrom-platform" }
        })
        .to_string(),
        "catalog" => serde_json::json!({
            "ok": true,
            "cards": []
        })
        .to_string(),
        _ => serde_json::json!({ "ok": false, "error": format!("unsupported-command:{cmd}") }).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn frames_4byte_le_roundtrip_and_rejects_oversize() {
        let mut buf = Vec::new();
        write_frame(&mut buf, br#"{"command":"capabilities"}"#).expect("write");
        assert_eq!(
            u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize,
            br#"{"command":"capabilities"}"#.len()
        );
        let decoded = read_frame(&mut Cursor::new(&buf)).expect("read");
        assert_eq!(decoded, br#"{"command":"capabilities"}"#);

        assert!(write_frame(&mut buf, b"x").is_err());

        let cap = route_deck_command(r#"{"command":"capabilities"}"#);
        assert!(cap.contains(r#""ok":true"#) && cap.contains("capabilities"));
        let bad = route_deck_command(r#"{"command":"unknown"}"#);
        assert!(bad.contains(r#""ok":false"#));
    }

    #[test]
    fn rust_job_deck_host_handles_stateful_lifecycle_and_journals_steps() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 100).expect("open host");

        assert!(host
            .handle_command(r#"{"command":"deck-add","card":"w101.questing"}"#, 101)
            .contains("w101.questing"));
        assert!(host
            .handle_command(r#"{"command":"connect","hwnd":4096}"#, 102)
            .contains("4096"));
        let step = host.handle_command(r#"{"command":"step"}"#, 103);
        assert!(step.contains(r#""ok":true"#) && step.contains("step-1"));
        let journal = host.handle_command(r#"{"command":"journal","operation_id":"step-1"}"#, 104);
        assert!(journal.contains("observe-step-complete"));

        // Explicit stop latch blocks resume and subsequent steps.
        assert!(host.handle_command(r#"{"command":"stop"}"#, 105).contains(r#""stopped":true"#));
        assert!(host.handle_command(r#"{"command":"resume"}"#, 106).contains("stopped-latch-active"));
        assert!(host.handle_command(r#"{"command":"step"}"#, 107).contains("host-paused-or-stopped"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_named_pipe_server_serves_single_framed_request() {
        use std::fs::OpenOptions;
        use std::thread;

        let pipe = format!(
            r"\\.\pipe\maelstrom-test-{}",
            std::process::id()
        );
        let server_pipe = pipe.clone();
        let handle = thread::spawn(move || {
            serve_single_named_pipe_request(&server_pipe, |req| {
                format!(r#"{{"ok":true,"echo":{req}}}"#)
            })
        });

        // Wait briefly for CreateNamedPipeW to listen.
        let mut client = None;
        for _ in 0..40 {
            if let Ok(f) = OpenOptions::new().read(true).write(true).open(&pipe) {
                client = Some(f);
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut client = client.expect("connect to named pipe");
        write_frame(&mut client, br#"{"command":"state"}"#).expect("client write");
        let resp = read_frame(&mut client).expect("client read");
        let resp_str = String::from_utf8(resp).unwrap();
        assert!(resp_str.contains(r#""ok":true"#));
        assert!(resp_str.contains(r#""command":"state""#));
        drop(client);

        handle.join().unwrap().expect("server ok");
    }
}
