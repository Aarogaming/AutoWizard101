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
